---
id: SPC-1570
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5851,
    REQ-5852,
    REQ-5853,
    REQ-5854,
    REQ-5855,
    REQ-5856,
    REQ-5857,
    REQ-5858,
    REQ-9947,
    REQ-9948,
    REQ-5860,
    REQ-5861,
    REQ-5862,
    REQ-5863,
    REQ-5864,
    REQ-5865,
    REQ-5866,
    REQ-5867,
    REQ-8495,
    REQ-8496,
    REQ-8498,
    REQ-8512,
    REQ-8525,
  ]
---

# Kotlin resolution diagnostics (K06)

## Status

- **Descriptors in `kind.rs`:** 17 (`K06001`–`K06017`), all `Error` with
  `Counterpart::Kotlinc`.
- **16 emitted:** `K06001`–`K06004`, `K06006`–`K06017`. The fixtures in
  `tests/diagnostics/kotlin/06-resolution/` cover the conditions and
  clean cases. `K06013` is verified by byte-level unit tests over
  temporary JARs; `K06014` has compiler-judged class-file fixtures.
- **1 registered without an emission site:**
  `K06005 ResolutionToClassifier` (`REQ-5855`). A bare classifier in
  value position reports `K06009`; `K06005` stays registered for
  `kotlinc`'s call-resolution `RESOLUTION_TO_CLASSIFIER`, which no rule
  emits.
- **Emitting crates:**
- `vlie-inference-member-attribution` (`call.rs`),
  `vlie-inference-receiver-lookup` (`lib.rs`),
  `vlie-inference-call-selection` (`kotlin_call_diagnostics.rs`,
  `delegate.rs`), `vlie-inference-expression-disambiguation`
  (`callable_ref_mod.rs`), `vlie-inference-candidate-mapping`
  (`setter_access.rs`), `vlie-inference-functional` (`func.rs`),
  `vlie-inference-expressions` (`convention.rs`, `flow.rs`): `K06004`,
  `K06006`–`K06009`, `K06011`, `K06012`, `K06015`–`K06017`.
- `vlie-analysis-declarations-kotlin` (`semantic/resolution.rs`,
  `semantic/resolution_labels.rs`): `K06001`–`K06003`, `K06008`,
  `K06010`.
- `vlie-analysis-hir-kotlin` (`hir/tested_types.rs`): `K06001`,
  `K06008`.
- `vlie-name-resolution` (`import_map.rs`): `K06013`.
- `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`):
  `K06014`.
- `vlie-ide-code-actions` (`code_actions.rs`) attaches the `AddImport`
  `quickfix` code action to `K06001` and `K06004` and emits no
  diagnostics.

## Scope

Theme `06` covers Kotlin names that fail to bind: unresolved references,
types, members, and labels; references to the wrong kind of entity;
ambiguity between equally applicable candidates; and corrupt or
incomplete classpath dependencies. It defines 17 descriptors (`K06001`
through `K06017`), of which 16 are emitted and 1 (`K06005`) is
registered in `kind.rs` without an emission site.

## Boundary

- **Stage split**: Use-site checks that depend on receiver or expression
  types run as model by-products of the `inference` walk
  (`vlie-inference-bodies`) so semantic checks never rebuild walk state;
  the import-level classpath check (`K06013`) runs in `file_import_map`
  (`vlie-name-resolution`); missing superclass dependencies (`K06014`)
  are checked during inheritance analysis; model-only checks (`K06001`,
  `K06002`, `K06003`, `K06010`) run in semantic analysis
  (`vlie-analysis`).
- **Code split rationale**: Known binding-failure causes split out of
  `K06004` because each cause drives a distinct diagnostic hint and
  `quickfix` code action (for example, qualifying `Outer.Nested` versus
  correcting a misspelling). Likewise, Vlie splits `kotlinc`'s single
  `UNRESOLVED_REFERENCE` factory across syntactic categories rather than
  reporting one code: unlike Java (which splits use sites into `J06001`,
  `J06004`, `J06005`, and `J06006`), Kotlin places the split boundary
  between type position (`K06001`, semantic analysis) and use site
  (`K06004`, inference walk), unifying callee, bare name, qualifier
  segment, and property/field under `K06004` while keeping extension and
  annotation categories out of this pass. This split drives distinct
  messages and per-code `quickfix` code action candidates:
  `vlie-ide-code-actions` `AddImport` offers types and typealiases only
  for `K06001`, and also offers top-level functions, properties, and
  receiver-compatible extensions for `K06004` (`SPC-0370`). If extension
  or annotation resolution needs no separate code, those categories stay
  in `K06004`.
- **Absorbing error recovery**: Every condition yields an absorbing
  poison (`ResolvedName::Error`, `PathResolution::Unresolved`,
  `TypeKind::Error`), so one root cause produces one diagnostic and
  sibling references keep resolving.
- **Standard-library prerequisite**: Complete Kotlin resolution requires
  the standard library, including `.kotlin_builtins` core types. If a
  compilation lacks the library, `J33062` reports the workspace
  configuration fault (SPC-1833). Resolution still uses the visible
  classpath, and a resolver `None` follows the ordinary use-site rules,
  including suppression for classpath-incomplete files (SPC-0150).
- **Hand-offs**: An unresolved import is `K03001`; `break@`/`continue@`
  undefined labels are `K19004`; a `return@` to a label on a loop, a
  call or another expression that is no function is `K19006`; nested
  same-name labels emit only the warning `K19008` at the shadowing
  definition and never an `AMBIGUOUS_LABEL` error at the reference site
  because Kotlin deterministically binds every label reference to the
  innermost enclosing construct (`kotlinc` warns `LABEL_NAME_CLASH` at
  the inner definition) — a reference-site error applies only if
  `kotlinc` rejects nested same-name labels or Vlie's label binding
  stops selecting the innermost enclosing construct deterministically;
  the type-aspect applicability twin of `K06008` is theme `11`; `K06013`
  is the Kotlin counterpart of Java `J04005`.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Descriptor                             | Level | Counterpart                                                                                                                                              | Stage                        | Status                 |
| -------- | -------------------------------------- | ----- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------- | ---------------------- |
| `K06001` | `KUnresolvedTypeRef`                   | Error | `kotlinc["UNRESOLVED_REFERENCE"]`                                                                                                                        | Semantic analysis            | Emitted                |
| `K06002` | `KUnresolvedLabel`                     | Error | `kotlinc["UNRESOLVED_LABEL"]`                                                                                                                            | Semantic analysis            | Emitted                |
| `K06003` | `KEnumEntryAsType`                     | Error | `kotlinc["ENUM_ENTRY_AS_TYPE", "UNRESOLVED_REFERENCE"]`                                                                                                  | Semantic analysis            | Emitted                |
| `K06004` | `KUnresolvedReference`                 | Error | `kotlinc["UNRESOLVED_REFERENCE", "HAS_NEXT_MISSING", "NEXT_MISSING", "DSL_SCOPE_VIOLATION", "NO_GET_METHOD", "NO_SET_METHOD", "FUNCTION_CALL_EXPECTED"]` | Inference                    | Emitted                |
| `K06005` | `KResolutionToClassifier`              | Error | `kotlinc["RESOLUTION_TO_CLASSIFIER"]`                                                                                                                    | —                            | Registered (unemitted) |
| `K06006` | `KNestedClassViaInstance`              | Error | `kotlinc["NESTED_CLASS_ACCESSED_VIA_INSTANCE_REFERENCE", "UNRESOLVED_REFERENCE"]`                                                                        | Inference                    | Emitted                |
| `K06007` | `KFunctionExpected`                    | Error | `kotlinc["FUNCTION_EXPECTED", "UNRESOLVED_REFERENCE", "NONE_APPLICABLE"]`                                                                                | Inference                    | Emitted                |
| `K06008` | `KOverloadResolutionAmbiguity`         | Error | `kotlinc["OVERLOAD_RESOLUTION_AMBIGUITY", "ASSIGN_OPERATOR_AMBIGUITY", "NONE_APPLICABLE"]`                                                               | Inference, semantic analysis | Emitted                |
| `K06009` | `KNoCompanionObject`                   | Error | `kotlinc["NO_COMPANION_OBJECT"]`                                                                                                                         | Inference                    | Emitted                |
| `K06010` | `KExpressionExpectedPackageFound`      | Error | `kotlinc["EXPRESSION_EXPECTED_PACKAGE_FOUND"]`                                                                                                           | Semantic analysis            | Emitted                |
| `K06011` | `KUnresolvedReferenceWrongReceiver`    | Error | `kotlinc["UNRESOLVED_REFERENCE_WRONG_RECEIVER"]`                                                                                                         | Inference                    | Emitted                |
| `K06012` | `KCallableReferenceLhsNotAClass`       | Error | `kotlinc["CALLABLE_REFERENCE_LHS_NOT_A_CLASS", "CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR"]`                                                          | Inference                    | Emitted                |
| `K06013` | `KDeserializationError`                | Error | `kotlinc["DESERIALIZATION_ERROR"]`                                                                                                                       | Import map                   | Emitted                |
| `K06014` | `KMissingDependencyClass`              | Error | `kotlinc["MISSING_DEPENDENCY_CLASS", "MISSING_DEPENDENCY_SUPERCLASS"]`                                                                                   | Inheritance analysis         | Emitted                |
| `K06015` | `KConventionCallAmbiguity`             | Error | `kotlinc["DELEGATE_SPECIAL_FUNCTION_AMBIGUITY", "ITERATOR_AMBIGUITY", "HAS_NEXT_FUNCTION_AMBIGUITY", "NEXT_AMBIGUITY", "COMPONENT_FUNCTION_AMBIGUITY"]`  | Inference                    | Emitted                |
| `K06016` | `KContextSensitiveResolutionAmbiguity` | Error | `kotlinc["CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY"]`                                                                                                      | Inference                    | Emitted                |
| `K06017` | `KAmbiguousContextArgument`            | Error | `kotlinc["AMBIGUOUS_CONTEXT_ARGUMENT"]`                                                                                                                  | Inference                    | Emitted                |

Taken together, the codes in this theme report unresolved references at
callees, bare names, dotted qualifier segments, and member accesses
without flagging constructor properties, `it`, context parameters,
top-level properties, enum entries, companion members, or matching
extensions (`K06004`) (REQ-8495); report wrong-kind references — an enum
entry used as a type (`K06003`), a classifier used as a value that has
no companion object (`K06009`), a nested class reached through an
instance (`K06006`), a package name in expression position (`K06010`),
and a callable reference to an annotation constructor (`K06012`)
(REQ-8496); and report overload resolution ambiguity (`K06008`) and an
extension called on an incompatible receiver type (`K06011`) (REQ-8498).

### K06001 UnresolvedTypeRef

- Trigger: `KotlinUnresolvedTypeRefCheck` inspects every type position
  (value, context, catch, and constructor parameter, return and receiver
  type, property type, `typealias` expansion, supertype including
  anonymous `object : T`, type-parameter bound, and the operand of `as`,
  `as?`, `is`, and `when` `is` conditions) with
  `SemanticContext::resolve_type_ref_at`, walking type arguments with an
  explicit worklist, including qualifier arguments and excluding
  annotation and default-value expressions. It fires only for a named
  `KT_USER_TYPE` head (with nullable, function, parenthesized,
  definitely-non-null and annotation wrappers unwrapped) with a
  non-empty name that is not an in-scope type parameter and for which
  resolution returns `None`, unless a scope around it declares the name:
  a block, as a local class or an earlier `typealias`; a body, as a
  classifier of its own, of its companion object or of a supertype,
  including classifiers in anonymous object bodies; or, for a name
  without a qualifier, the top level of the file. When lexical alias
  resolution selects a modeled member alias whose expansion is an error,
  the syntax fallback does not recover the reference through that
  declaration name or an outer namesake. A nearer local declaration
  still shadows the member alias. A name that a file's alias declares
  isn't reported where the alias is used, because an unresolved name in
  what the alias stands for is reported there. Nor is any use of a
  declared `typealias`, of any file or library, whatever it expands to,
  except a name that closes an alias cycle: in the type of an alias on
  the cycle, or in a class header. A name that several classifiers share
  is `K06008`. A declaration's header is outside its body, so its own
  nested classifiers don't count there. A `typealias` gives no access to
  the classes nested in the type it names, so `Alias.Nested` is reported
  at its last name. Nor does a type parameter qualify a name: `p.Name`
  reads the classifier or the package `p`, and is reported at its last
  name when they have no `Name`, also where a bound of the type
  parameter `p` has one. (REQ-5851) Type-parameter lookup uses the same
  lexical query as the semantic resolver, comparing identifiers without
  quoting backticks and stopping at non-inner member classifiers,
  including companion objects. Class modifier annotations exclude their
  own type parameters; callable modifier annotations include theirs. A
  companion member receiver naming the unavailable outer class's type
  parameter is owned by K09015, using the same predicate as the generics
  check.
- With `ContextSensitiveResolutionUsingExpectedType` enabled, a bare
  name without type arguments after `is` may also name a classifier
  nested in the tested value's type. `UnresolvedTestedType` reports such
  a name when neither its scope nor the type inference recorded for the
  check resolves it. (REQ-5851)
- Message:
  `"Unresolved reference '{0}' in type position. Import the type, add the dependency, or correct the name."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/resolution.rs`),
  and the HIR tier
  (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/tested_types.rs`)
  for a tested name with context-sensitive resolution; FIR
  `UNRESOLVED_REFERENCE` (type position).

### K06002 UnresolvedLabel

- Trigger: `KotlinUnresolvedLabelCheck` asks `return_target`
  (`crates/syntax/vlie-ast-kotlin/src/labels.rs`) for the target of each
  `return@x` and reports `ReturnTarget::Unresolved`. The walk outward
  from the `return` checks each explicit `x@`, the implicit label of
  each function literal and anonymous function, which is the name of the
  function it is an argument of, and the name of each declared function.
  An explicit label hides the implicit one. A property accessor, a
  constructor and an initializer block have no label. (REQ-5852)
- Message:
  `"Unresolved label '@{0}'. No enclosing loop or function carries this label. Add a matching label, or use an in-scope one."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/resolution_labels.rs`);
  FIR `UNRESOLVED_LABEL`.

### K06003 EnumEntryAsType

- Trigger: a qualified type head such as `Color.RED` binds nothing, its
  prefix resolves via `resolve_type_ref_to_id` to an `enum` declaration,
  and the final segment matches one of its enum constants; the check
  owns the node and suppresses `K06001`. (REQ-5853)
- Message:
  `"Use of an enum entry name as a type is prohibited. Use the enum type '{0}' instead."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/resolution.rs`);
  FIR `ENUM_ENTRY_AS_TYPE` for source enum entries, and
  `UNRESOLVED_REFERENCE` for a class-file entry.

### K06004 UnresolvedReference

- A bare name that is the target of an assignment is resolved for
  navigation but never reports `K06004`, even when it does not resolve,
  because a target such as a Java field reached through a lambda's
  implicit receiver does not resolve yet and reporting it would flag
  valid code.
- Trigger: inference-walk sites (callees, constructor and supertype
  constructor calls, bare names, property or field accesses, callable
  references, and plain-assignment setter writes) and one pass over the
  walk's result (operators).
- Callee (`infer_call`): receiver member lookup followed by scope
  resolution yields no candidate. On a compiled Kotlin class, member
  lookup uses Kotlin-visible metadata names (`members_named_in`),
  excluding JVM-only property getters, setters, and backing fields
  (`PropertyPart`), `$default` bridges (`DefaultBridge`), and JVM-only
  names of renamed functions (`@JvmName`, value-class mangling, internal
  `$module` suffixes), so calling or referencing those JVM names reports
  `K06004` when no Kotlin extension is in scope and falls through to an
  in-scope extension otherwise. A call on a receiver whose own type is
  `TypeKind::Error` reports nothing, because the receiver already
  carries the root-cause diagnostic and its unknown type can't show the
  callee is missing, as kotlinc reports the receiver alone. A member
  call on a callable reference looks in its reflection class
  (`SPC-0560`), so `Node::plain.get(node)` resolves and
  `node::plain.set(2)` on a `val` reports. A `for` loop's synthetic
  `hasNext()` and `next()` (`SPC-0610`) each report when the iterator's
  type lacks them. A Java generic call with explicit type arguments
  supplies the substituted result type of the applicable method to the
  following member and extension lookups (`SPC-0550`). Nullable
  extension receivers remain available after this substitution; a
  missing extension on a known receiver still reports `K06004`. An
  applicable local receiver-function value, including an implicit lambda
  parameter, resolves through a written receiver without `K06004`. A
  Kotlin library callback supplies its declared, substituted lambda
  receiver to the scope tower, including suspend and nested receiver
  lambdas (`SPC-0560`). Members and applicable extensions reached
  through those receiver scopes resolve without this diagnostic.
  (REQ-7341, REQ-9716) The lookup after `invoke()` on a function-typed
  or function-bounded extension receiver uses its substituted result
  type (SPC-0560, REQ-2259), including across nested lambdas.
- An extension-function-type callback from Kotlin source or binary
  metadata binds its receiver before member resolution, including when
  the callee is package-qualified or the receiver is a Java class.
  Explicit `this`, labeled `this` and bare calls can select the
  receiver's instance members. For example, `timer`, `fixedRateTimer`
  and `timerTask` callbacks resolve `TimerTask.cancel()` even inside
  another class (`SPC-0550`, `SPC-0560`, REQ-9716).
- A callback parameter or receiver whose known type is `Any` has the
  member scope of `Any`. Missing properties report `K06004` on explicit
  parameters, implicit parameters and written lambda receivers. Smart
  casts within the callback still give the receiver their narrowed type.
  A top type supplied as recovery for an unknown expression does not
  establish that its member is absent. (REQ-5854)
- API-version availability: Kotlin callable declarations (library and
  source functions, properties, property getters and setters,
  constructors, source enum entries, and typealiases in constructor-call
  or callable-reference position, including the expanded class's own
  bound) annotated with `@SinceKotlin("V")` (including three-part
  `major.minor.patch` bounds, without `@WasExperimental`) or carrying a
  hidden `API_VERSION` requirement newer than the compilation's
  effective Kotlin API version (`vlie_salsa::kotlin_api_version`,
  defaulting to the language version when `-api-version` is omitted),
  and those that version hides through
  `@Deprecated(level = DeprecationLevel.HIDDEN)` or `hiddenSince`, are
  excluded at use sites according to `KotlinApiUseSite` (`Read`,
  `Write`, or `Reference`). `@get:SinceKotlin` restricts reads while
  allowing writes and callable references; `@set:SinceKotlin` restricts
  writes while allowing reads and callable references. API filtering
  runs after override shadowing so a hidden override shadows its base
  declaration rather than falling back to it, and member imports remain
  unfiltered so importing an unavailable member does not emit `K03001`.
  Compiled bytecode enum entries remain exempt. Competing available
  overloads win normally; when no applicable callable remains, when a
  constructor or supertype constructor call or a callable reference has
  only API-hidden targets, or when a plain assignment (`Write::Assign`)
  targets a property whose `@set:SinceKotlin` setter is unavailable,
  `K06004` is reported. Syntax gates remain governed by the language
  version independently of `-api-version`. (REQ-5854)
- Callable reference (`callable_ref::infer_with_expected`): a complete
  candidate collection with no callable declaration reports the missing
  name; an incomplete collection or speculative selection stays silent.
  A resolved constructor rejected for access or class kind reports its
  visibility or instantiation diagnostic instead (`SPC-1550`,
  `SPC-1650`). Completeness requires a resolved applied receiver
  (including the class view of an array) and its supertypes. Function
  types, primitive types, type parameters, intersections, and receivers
  containing inference variables do not establish exhaustive member
  lookup. An unqualified reference requires every implicit receiver to
  be a resolved applied type with a complete supertype chain.
- Bare name (`infer_path`): a dotted qualifier's first segment that is
  neither a package nor a type, or a standalone name with no candidate
  after the resolution guards. A bare `when` condition also resolves
  against the subject's sealed hierarchy as described under `K06016`. A
  Java synthetic property or an applicable extension property accessed
  by bare name supplies its own type even beside a same-named method, so
  subsequent member accesses resolve on that property type. Java record
  accessors and methods exposed as mapped Kotlin properties supply their
  value types. The `isInitialized` extension on a `lateinit` property
  reference supplies `Boolean`, directly or through an inferred getter
  (SPC-0560). Consequently, conditions and the `!` operator on its
  result resolve, including through bare reads of a companion getter
  (REQ-8495). Ordinary member, local, and captured functions do not hide
  values, classifiers, or package qualifiers (REQ-9716).
- Package member (`report_missing_package_member`): `a.b.name` reads a
  name that the package `a.b` declares neither in source nor in a
  classpath library, as a property, function, class, type alias or
  subpackage. A missing name that another `.` segment follows is the
  qualifier walk's report (`kotlin_classify_qualifier`), and a value or
  type named like the first segment hides the package.
- Property or field (`infer_field_access`): `recv.member` is absent from
  the effective receiver type and its resolved supertypes, including
  each component of a smart-cast intersection (`SPC-0560`), after
  enum-entry selection, which Kotlin makes only through a type
  qualifier, and in-scope extension suppression, with declared owners
  and fully resolved supertype chains. For an intersection, every
  component must have known members before absence is reported. Kotlin
  instance receivers (explicit receivers, `this`, and implicit extension
  or lambda receivers) exclude static Java fields, Java and Kotlin enum
  entries, and Kotlin class-level static properties before selecting
  candidates. Object and companion properties remain instance members
  even with static JVM backing fields. A static-only value or enum entry
  reached through an instance reports `K06004` when no synthetic
  property or extension matches. Static type qualifiers select static
  values, and bare names inside a Kotlin subclass of a Java class still
  reach inherited static fields. (REQ-5854, REQ-9716)
- Operator (`operator_selection::report`): an operator whose function
  neither the receiver's type nor an extension in scope declares, such
  as `a + b` without `plus`. A missing `get` or `set` is kotlinc's
  `NO_GET_METHOD` or `NO_SET_METHOD`, reported at the brackets. A
  receiver or an operand of an unknown type reports nothing
  (`SPC-0560`). (REQ-6456, REQ-6458)
- Hidden receiver (`check_dsl_scopes`): a bare name or call selects a
  member or an extension through an implicit receiver that shares a
  `@DslMarker` annotation with a nearer one, in nested builder literals
  or a member extension. (REQ-2525)
- The name of a class, interface or enum class as a receiver (`Foo.bar`,
  `Foo.baz()`, Java `J.stat`) is no instance of it
  (`walk/receivers.rs`). A read or a call selects the class's static
  members and nested classifiers, and then has the class's own companion
  object as its receiver, with what the companion inherits and the
  extensions it takes, including imported extensions on a companion
  declared in Kotlin metadata. The companion type participates in
  receiver applicability even when the call omits default arguments. For
  an enum class (source or bytecode, Java or Kotlin), Kotlin lookup
  (`DeclProvider::members_named_in`) exposes Kotlin's read-only
  synthetic `entries: kotlin.enums.EnumEntries<E>` property with a real
  member identity when no declared static field, property, enum
  constant, or nested classifier shadows `entries`; Java lookup never
  sees it. An instance member neither answers nor hides a companion
  member. The companion is a receiver as any value is, with its Java
  getters and with a property it hides yielding to another, and a lambda
  argument takes its parameters from the same static scope and then the
  companion. When nothing takes the name and the class and its companion
  are fully known, the access reports an unresolved reference, matching
  kotlinc 2.x. The serialization-generated companion member `serializer`
  participates in the same member lookup as source-written companion
  methods, including beside imported functions of that name (REQ-9716).
  Beside a companion, a call of a static entry or property that can't be
  invoked reports `K06007`, and a static function keeps its argument
  diagnostics. An `object`'s name is its instance. (REQ-9948)
- A Kotlin library enum exposes its generated static `entries` property
  to Kotlin readers at language version 1.9 or later (`SPC-0730`). Its
  class-name read selects the static property even beside a same-named
  instance property; an enum value reads the instance property. Its
  non-null `EnumEntries<Owner>` type supplies the enum's element type to
  further member and operator lookup. A missing static member still
  reports `K06004`. (REQ-9716)
- A name read with no call is a variable, a property or a classifier: a
  function of the same name takes no part, so a member, inherited or
  local `fun names()` leaves `names.all { … }` reading a `names`
  property further out (`SPC-0600`), and a function hides no package
  either. A qualifier chain ends at a package's top-level source
  property, whose members the rest selects. A name only a function
  answers has no value or type, and is not reported as unresolved,
  unless every such function is an extension that no implicit receiver
  there fits. That read is reported as a bare call of it is: `K06004`
  where there is no implicit receiver, `K06011` where there is one.
  (REQ-9716)
- Resolved without a report: locals, parameters, loop and destructuring
  variables, implicit receivers, class members, extensions, top-level
  functions, import-map names, a same-file top-level property, an
  in-scope type or type parameter, a same-file classifier or enum entry,
  a typed enclosing `context(...)` parameter, `it` in a lambda without a
  parameter list whose expected type gives it one parameter or is
  unknown (`SPC-0560`), and primary-constructor `val`/`var` parameters.
  A name unresolved only because the environment lacks a stdlib member
  table (`length`, `println`) reports like any other unresolved
  reference. An `it` reports when no lambda around it, including one
  around the class whose member holds it, takes an implicit parameter:
  in `{ -> it }`, `{ box -> it }`, a lambda whose expected type takes no
  parameter or several, and a lambda without a target or with one that
  is no function type, as in `val f = { it }`, `val f: Any = { it }` and
  `listOf({ it })`.
- A call `x.p(…)` that no member function `p` takes reads the property
  `p` that the class of `x` or a supertype declares, and invokes its
  value. A class name as the receiver reads its companion object's
  property. An accessible value of a function type gives the call that
  function type's result and answers before an extension function named
  `p`. Another value is asked after the extensions: it reports `K06007`
  when it can't be invoked, and otherwise leaves the call's type
  unknown. (REQ-5854, REQ-5857)
- A member extension property declared on an implicit dispatch receiver
  can supply the callable value, including when a receiver lambda
  supplies the dispatch receiver. The extension receiver can be explicit
  or implicit, and an in-scope extension `invoke` can call the
  property's value without `K06004`. Generic dispatch receivers supply
  their own and inherited type arguments, and local and anonymous
  classes supply member extensions through their declaring bodies.
  Inapplicable property values leave later tower levels open
  (`SPC-0550`, REQ-9716).
- A member extension function called on an implicit receiver takes any
  implicit receiver in scope as its extension receiver, a function
  literal's or a declaration's. Its dispatch receiver is the innermost
  implicit receiver with the declaring class's members and supplies the
  class's type arguments for the extension receiver, the parameters and
  the result.
- A call on a receiver of unknown type takes only an extension as its
  candidate, and reports nothing about how its arguments fit it. A
  written or implicit value receiver with an unresolved upper bound or
  incomplete inheritance hierarchy likewise leaves extension candidates
  inconclusive for argument application diagnostics. A bare recovery
  extension call considers incomplete enclosing implicit receivers
  (`SPC-0550`). A function or class member that declares no receiver
  doesn't answer a call on an unknown receiver, so the call reports
  nothing and its type is unknown. (REQ-5854, REQ-6102)
- A bare, receiver-less constructor call such as `Plain()` inside a
  function body resolves as a constructor call when the class is
  declared in the same file, another file, or an enclosing lexical
  block. A local class is visible from its declaration through the rest
  of its block, including nested blocks, and its applicable constructors
  take part in call selection without reporting `K06004`. (REQ-8512)
- Message:
  `"Unresolved reference '{0}'. No callable, member, or name with this identifier is visible here. Check the spelling, add an import, or define it."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`,
  `crates/infer/vlie-inference-receiver-lookup/src/lib.rs`,
  `crates/infer/vlie-inference-diagnostics/src/dsl_scope.rs`); FIR
  `UNRESOLVED_REFERENCE` at an explicit use, `DSL_SCOPE_VIOLATION` at a
  hidden receiver's member, `HAS_NEXT_MISSING` and `NEXT_MISSING` at a
  `for` loop’s iterable for the corresponding implicit calls, and
  `FUNCTION_CALL_EXPECTED` when reading a mapped Java function that has
  no corresponding property. One code unifies Java's name, method, and
  qualifier-segment split.

### K06005 ResolutionToClassifier

- Trigger: none. The descriptor is registered for `kotlinc`'s
  `RESOLUTION_TO_CLASSIFIER`, a call-resolution error; a classifier name
  in bare value position reports `K06009` instead, so no rule emits
  `K06005`. (REQ-5855)
- Message:
  `"Resolution to the classifier '{0}' is not appropriate here. Use a value, a constructor call '{0}(...)', or the companion object."`
- Emission: none; FIR `RESOLUTION_TO_CLASSIFIER`.

### K06006 NestedClassViaInstance

- Trigger: a selector resolves to a nested type of the receiver's class
  (`vlie_resolve::resolve_nested_type_in`), as a field access in
  `infer_field_access` or a constructor call in `infer_call`, and the
  receiver is not recorded as a static type reference (a bare classifier
  name or a nested-type access). (REQ-5856)
- Message:
  `"Nested class '{0}' accessed via an instance reference. Qualify it with the class name: '{1}'."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`,
  `crates/infer/vlie-inference-receiver-lookup/src/lib.rs`); FIR
  `NESTED_CLASS_ACCESSED_VIA_INSTANCE_REFERENCE` or
  `UNRESOLVED_REFERENCE` at an instance selector.

### K06007 FunctionExpected

- Trigger: a call's callee resolves to a value (local, parameter,
  property, or field) whose type is not invokable, and no function of
  the name that the call can mean is in scope behind it. A type is
  invokable when it is a structural function type, when it or any
  supertype declares `invoke`, or when an `invoke` member or
  `operator fun T.invoke` extension is visible. A source `invoke`
  extension counts only when it takes the value as its receiver. A value
  the call can't mean, as one none of whose `invoke`s takes the
  arguments, hides no function of its name farther out: `f()` beside a
  `val f: Int` calls that function. In a call with an explicit receiver,
  a value of a function type without a receiver, or a local extension
  function or extension-function value whose receiver doesn't take the
  call's, can't be meant either, so a parameter `first: Int` or
  `first: () -> Int` doesn't hide the standard library's `first`
  extension from `xs.first()`. It fires only when the whole supertype
  closure is known; an unsolved inference variable, type parameter, or
  intersection is not flagged. (REQ-5857)
- Message:
  `"Expression '{0}' of type '{1}' cannot be invoked as a function — no 'invoke' operator is found. Remove the call parentheses, or provide an 'invoke' operator."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`);
  FIR `FUNCTION_EXPECTED`, `UNRESOLVED_REFERENCE`, or `NONE_APPLICABLE`
  for a failed lookup of an invokable value.

### K06008 OverloadResolutionAmbiguity

- Trigger: `kotlin_overload_ambiguity` reads the applicable candidates
  from the selected Kotlin scope level, including imported library
  overloads, package-qualified calls, constructors, written receiver
  calls, and ordinary calls through a lambda receiver. Synthesized
  convention calls use `K06015`. At least two signatures apply and there
  is no unique most specific signature. The applicable pool excludes
  lower-priority Kotlin declarations, those annotated
  `LowPriorityInOverloadResolution` and those requiring Java SAM
  conversion, when an ordinary candidate applies at the same level
  (SPC-0550). Specificity compares the function types of converted SAM
  parameters. For callable references, it compares declared extension
  receivers, including local and captured extensions, alongside the
  function parameters, using the same Kotlin signature constraints as
  ordinary calls. Callable-reference applicability holds the enclosing
  declaration's type parameters rigid, so a concrete argument cannot
  satisfy an unrelated enclosing type variable simply by satisfying its
  bound (SPC-0550). A more specific receiver can select a unique
  declaration even when the reference function types have identical
  parameters (`SPC-0560`). A generic Java `BiFunction` parameter with
  lower-bounded inputs can select the applicable `List<String>::plus`
  overload when its input types are lists, including when the call is an
  argument to an inherited overloaded setter accepting a
  wildcard-bounded generic value or appears inside a generic Java SAM
  callback (REQ-5858). Incomparable receivers remain ambiguous even when
  only one of the declarations is generic. For ordinary calls, if no
  unique winner emerges, selection tries non-generic declarations and
  then the SAM conversion preference and declared parameter types
  (SPC-0550). Between mutually specific signatures, non-generic
  declarations take precedence over generic declarations, followed by
  fixed arity over variable arity and fewer omitted defaults. Generic
  signatures compare through the constraint solver with the full
  declared upper bounds of source and class-file type parameters
  (SPC-0550, SPC-0580). Distinct source overloads whose argument mapping
  yields the same formal types still compete. Class-file generic
  overloads retain recursive bounds with their type arguments
  (SPC-0580); calls such as `EnumSet.copyOf(EnumSet<Choice>)` and
  compiled overloads taking a list or a collection of recursively
  bounded elements select the narrower formal type. Extension candidates
  on a type-parameter, intersection, captured, aliased, flexible, or
  function receiver are filtered against all reachable upper-bound
  classes (`walk/receiver_bounds.rs`, `SPC-0550`): declared extensions
  check both receiver class membership and receiver type arguments
  (`walk/call.rs::takes_receiver`). Function receivers expose the
  parameterized function class and extensions test their full signature.
  Extension-function values and local extensions use the same class
  projection and argument check (`walk/extension.rs::receiver_accepts`),
  so extensions whose receivers do not match the bound (such as array
  overloads on a collection-bounded receiver) do not compete while
  genuinely ambiguous extensions that accept the bound report `K06008`.
  Mapped library extensions with the same formal types and specificity
  rank are grouped when each is at least as specific as the other
  (SPC-0550). Extension overloads that agree on a lambda's input types
  use those types to infer its result for applicability, including the
  numeric result overloads of `sumOf` (SPC-0550). An unresolved
  argument, receiver, reachable receiver upper bound, or applicable
  signature's effective parameter or receiver cannot establish ambiguity
  (REQ-5858). Nor can a candidate with a type parameter bounded by
  another of its own (`fun <T, S : T?> f(a: T, b: S)`), which kotlinc
  rejects when the two are given types with no common value. A common
  source set's function is one candidate in every source set that
  refines it, because `source_package_members` gives it once, under its
  declaring file (`SPC-0600`). An expect callable and a matching visible
  actual in a refining source set contribute one signature when the
  pairing is unique. Source declarations also replace their facade
  members in a recorded class output of their own or a refining
  compilation, before selection. A bytecode `@file:JvmMultifileClass`
  declaration is also one candidate, read from its declaring multi-file
  part (`k = 5`) while skipping the multi-file facade dispatcher
  (`k = 4`) (`SPC-0720`).
- Operators: an operator that several `operator` functions of one tier
  take, none of them the most specific, reports at the operator. So does
  a compound assignment whose assignment and value operators both apply
  to a target that can be reassigned, kotlinc's
  `ASSIGN_OPERATOR_AMBIGUITY` (`SPC-0560`). A call that lowering adds
  for a convention, such as a loop's `iterator()`, reports `K06015`
  alone. (REQ-6457)
- Callable references: an overloaded Kotlin callable reference
  (`walk/callable_ref.rs`) whose complete, known candidate set has two
  or more matching candidates with no unique most-specific winner after
  direct-over-adapted, member-over-extension, omitted-defaults, and
  specificity tie-breaking reports at the reference expression.
  Specificity includes the declared extension receivers even when the
  reference types have the same qualifier parameter. A standalone
  callable reference has its reflective class, which remains its type
  through inferred locals and properties used as call receivers.
- Classifiers: a name that several star imports of the file give
  different classes or typealiases, where no nearer scope has it. In a
  type or an annotation the report stands at the first segment, and a
  qualified name is ambiguous only when several of the classes have the
  rest of it. As a value or before a dot it stands at the name, unless
  exactly one of the classifiers is an object or has a companion object,
  which the name then reads. A call finds no constructor and reports
  `K06004` when no function has the name. Explicit imports that conflict
  report `K03005` alone (`SPC-0600`). (REQ-5858)
- Message:
  `"'{0}' is ambiguous: more than one candidate fits equally well. Qualify or import the name, or add an explicit type or cast, to select one."`
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-expression-disambiguation/src/callable_ref_mod.rs`,
  and `walk/resolve.rs` for a classifier read as a value), and semantic
  analysis (`KotlinAmbiguousClassifierCheck` in
  `semantic/kotlin/resolution.rs`) for a type or an annotation; FIR
  `OVERLOAD_RESOLUTION_AMBIGUITY`, or `NONE_APPLICABLE` where no
  classifier of the name has a value.

### K06009 NoCompanionObject

- Trigger: value-namespace resolution misses, or a classifier is
  selected through its enclosing classifier, and the name resolves to a
  type in value position of a Kotlin or KotlinScript file (not a dot
  receiver, call callee, or callable-reference left-hand side), and
  `kotlin_classifier_value` finds a class, interface, fun interface,
  enum class, or annotation class that is proven to declare no companion
  object. The declaration answers through
  `DeclProvider::companion_fact`: a source type from its item tree, a
  bytecode type from Kotlin metadata, a builtin from its table (`Byte`,
  `Short`, `Int`, `Long`, `Float`, `Double`, `Char`, `Boolean`,
  `String`, and `Enum` have a `Companion`). A readable class file with
  no `@Metadata` is a Java class and reports `CompanionFact::Absent`, so
  a Java library class, a Java source class, and a Java record are
  flagged; a class file javac cannot read, Kotlin metadata that failed
  to decode, and an unresolved or synthetic type report
  `CompanionFact::Unknown` and are not flagged. The declaration is the
  one the reader sees: a platform compilation reads the companion object
  of the `actual` class, and the common one that of the `expect` class
  (REQ-2547). A class, interface, fun interface, enum class, annotation
  class, value class, or record is classified; a type alias is not. A
  classifier name wins over a same-named function (a source or library
  factory such as `fun Shape(n: Int)` or `List(...)`), because a bare
  Kotlin name is never a function value. A name wrapped in parentheses
  is classified like the bare name. An `object`, a `companion object`,
  and `kotlin.Unit` are values. Member access, a call, and a callable
  reference through the name are not value uses; `Foo.bar` without a
  companion reports `K06004` (REQ-9948). (REQ-9947, REQ-5855)
- Message:
  `"Classifier '{0}' does not have a companion object, so it cannot be used as an expression. Add a 'companion object', or use an instance."`
- Emission: inference
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`); FIR
  `NO_COMPANION_OBJECT`.

### K06010 ExpressionExpectedPackageFound

- Trigger: `KotlinExpressionExpectedPackageCheck` finds an outermost
  `KT_DOT_EXPR` in value position (not a receiver of a further access,
  not a call callee, and not under an import or package directive). The
  path must consist entirely of name references connected by dots. A
  call, parenthesized or computed receiver is not a package path. The
  whole path is a real package and does not resolve to a type.
  `package_exists` uses Kotlin's package view, including packages and
  prefixes contributed only by top-level functions, properties or type
  aliases in Kotlin source. (REQ-5860)
- Message:
  `"Expression expected, but a package name was found. Append a member, e.g. '{0}.Date'."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/resolution.rs`);
  FIR `EXPRESSION_EXPECTED_PACKAGE_FOUND`.

### K06011 UnresolvedReferenceWrongReceiver

- Trigger: an access through a receiver that no member and no extension
  in scope takes, when the receiver's class and each of its supertypes
  are declared and exactly one candidate of the name takes another
  receiver (`receiver_miss`). The candidates are the extensions in the
  scopes the file declares or writes (its own and enclosing local
  scopes, its named imports, its package and its star imports), those
  among the members of an implicit receiver, as a `with` literal or a
  smart cast gives one, and, for a call, the values of a function type
  with a receiver: an implicit receiver's accessible property or a value
  in scope. The receiver type of a member extension of an implicit
  receiver is read through that receiver: on a `Scope<String>`,
  `fun List<T>.pick()` takes no `List<Int>`. Receiver-function values
  reached in different scopes count once per `invoke` declaration,
  identified by arity and suspension kind. Receiver incompatibility
  includes unsatisfied invariant type arguments of an inner class or its
  enclosing class (`SPC-0550`). A receiver's members count across its
  classes, supertypes and bounds, one for each signature, and one
  declaration reached two ways counts once. The access is a property
  read or write, `receiver.name` or `receiver?.name`, whose candidates
  are the extension properties and functions of the name, or a call,
  `receiver.name(...)`, `receiver?.name(...)`, `receiver name arg` or
  `receiver[index]`, whose candidates are the extension functions. The
  default imports are no such scope: kotlinc skips a default import
  whose receiver doesn't fit, so an access that only default-imported
  extensions of the name match, such as `sheet.trim()` on a class of the
  project, reports `K06004`. Two or more such extensions across those
  scopes, or one beside such a value, report `K11003`
  (`NONE_APPLICABLE`). An `expect` declaration beside `actual` ones of
  the name doesn't count, since the `actual` stands for the pair. A call
  a loop or a destructuring declaration desugars to reports `K06004`. An
  operator reports as a call through its receiver does, at the operator.
  (REQ-5861, REQ-6456). A call of a lexical receiver-function value,
  including an implicit lambda parameter, reports `K06011` when its
  written receiver does not fit and it is the only candidate. Multiple
  wrong-receiver candidates report `K11003` (REQ-8498). When a call
  retains one inapplicable candidate, its recovery result uses that
  candidate's instantiated return type. Thus a surrounding generic call
  can infer its result even though the wrong receiver is diagnosed.
  Distinct inapplicable declarations with no selected candidate leave
  the result unknown.
- Message:
  `"Candidate '{0}' is inapplicable because of a receiver type mismatch. Call it on a compatible receiver, or import the correct extension."`,
  where `{0}` is the accessed member name.
- Emission: inference
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs` for a
  property access,
  `crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`
  and
  `crates/infer/vlie-inference-candidate-mapping/src/property_invoke_candidates.rs`
  for a call); FIR `UNRESOLVED_REFERENCE_WRONG_RECEIVER`.

### K06012 CallableReferenceLhsNotAClass

- Trigger: in `infer_kotlin_callable_ref`, a `::Name` callable reference
  with no receiver and no type qualifier resolves to an annotation class
  (`DeclKind::AnnotationDecl`); a plain `::ClassName` for a normal class
  is a valid constructor reference. (REQ-5862)
- Message:
  `"The left-hand side of '::' must be a class, or a value that declares the referenced member. Provide a class or a receiver that declares the member."`
- Emission: inference
  (`crates/infer/vlie-inference-expression-disambiguation/src/callable_ref_mod.rs`);
  FIR `CALLABLE_REFERENCE_LHS_NOT_A_CLASS`,
  `CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR`.

### K06013 DeserializationError

- Trigger: a named import (`import p.Foo`) resolves through the
  classpath index (`classpath_type_id_from` mints a `TypeId`), and
  `classpath_class_unloadable` finds that `lookup_class_stub`, backed by
  `vlie_stubs::parse_class_from_bytes`, returns `None` or a stub
  carrying `UnreadableClass::ParseFailed` for the copy the importing
  compilation reads. Corrupt classes reached solely via star imports
  (`import p.*`) or unimported and transitive references are not probed
  by `file_import_map`. (REQ-5863)
- Message:
  `"Cannot read the class file for '{0}' — it is corrupt, truncated, or was compiled with an incompatible tool version. Check the dependency on the classpath."`
- Emission: `file_import_map`
  (`crates/frontend/vlie-declaration-resolution/src/import_map.rs`); FIR
  `DESERIALIZATION_ERROR`. Verified by byte-level unit tests over
  hand-built temporary JARs in
  `crates/frontend/vlie-declaration-resolution/src/import_map.rs`.

### K06014 MissingDependencyClass

- Trigger: a Kotlin class inherits a classpath type whose stub loads,
  and `classpath_class_missing_dependency` finds one of its immediate
  declared superclass or interfaces absent from the source and classpath
  of the reading file's compilation. Parameterized and member supertypes
  are resolved by their class identity. An unused import alone does not
  trigger the error. (REQ-5864)
- Message:
  `"'{1}' depends on '{0}', which is missing from the classpath. Add the transitive dependency that declares '{0}'."`,
  where `{0}` names the missing dependency and `{1}` names the subclass.
- Emission: Kotlin inheritance analysis, at the subclass header. FIR
  `MISSING_DEPENDENCY_SUPERCLASS`. The class-file golds
  `MissingDependencyClass_superclass.kt` and
  `MissingDependencyClass_unused_import_negative.kt` check the error and
  the near miss.

### K06015 ConventionCallAmbiguity

- Trigger: `lookup_operator`
  (`crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`)
  resolves a convention over the receiver's `members_over_type_closure`,
  one candidate per distinct owner, and finds two or more with the
  required arity.
- Delegate facet (`check_delegate_contract` in
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`):
  `provideDelegate` arity 2, `getValue` arity 2, and for a `var`,
  `setValue` arity 3; a `vararg` candidate counts as applicable.
- For-loop facet (`check_for_loop_convention_ambiguity` in
  `crates/infer/vlie-inference-call-selection/src/invoke_modifier_checks.rs`):
  `iterator` arity 0 over the iterable, then `hasNext` and `next` arity
  0 over `iterator`'s return type, all from the one synthetic `iterator`
  call; an ambiguous or unresolvable `iterator` stops the chain.
- Destructuring facet (`check_componentn_convention_ambiguity` in
  `crates/infer/vlie-inference-call-selection/src/invoke_modifier_checks.rs`):
  each `componentN` arity 0, checked per position.
- Scope-fallback and classpath boundary: Every candidate from
  `members_over_type_closure` is a verified member of the receiver's
  type or a supertype, so two arity-applicable members, neither of whose
  classes inherits from the other's, are a genuine ambiguity. An
  extension found in scope is a candidate only when its receiver accepts
  the actual one. The nearest scope that has one decides, and the most
  specific receiver wins there. When none is, the result is unknown and
  nothing is reported. `member_arity` reads source item trees and class
  files, and a library property's accessor is no candidate. `K06015`
  decides ambiguity among source members only: with a class-file member
  among the candidates the result is unknown and nothing is reported.
  (REQ-5865)
- Message:
  `"Method '{0}' is ambiguous for this expression. Disambiguate the receiver type, or remove the conflicting extension."`,
  where `{0}` names `getValue`, `setValue`, `provideDelegate`,
  `iterator`, `hasNext`, `next`, or `componentN`.
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`,
  invoked by
  `crates/infer/vlie-inference-call-selection/src/invoke_modifier_checks.rs`);
  FIR `DELEGATE_SPECIAL_FUNCTION_AMBIGUITY`, `ITERATOR_AMBIGUITY`,
  `HAS_NEXT_FUNCTION_AMBIGUITY`, `NEXT_AMBIGUITY`,
  `COMPONENT_FUNCTION_AMBIGUITY`.

### K06016 ContextSensitiveResolutionAmbiguity

- Trigger: in Kotlin or KotlinScript, `infer_pat`
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`)
  calls `resolve_when_shorthand`
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`) for a
  `when` arm's single-segment path when
  `ContextSensitiveResolutionUsingExpectedType` is enabled
  (`-Xcontext-sensitive-resolution`, off by default). With the feature
  off, ordinary name resolution applies. The subject's applied type
  supplies enum constants and singleton `object` leaves reachable
  through sealed subtypes. The traversal uses
  `vlie_inference_bodies::kotlin_sealed_subtypes`, shared with CFG
  coverage, which follows named workspace subtype edges for Kotlin
  source declarations, Kotlin sealed-subclass metadata for binaries, and
  resolved Java permits for Java declarations. It visits each type at
  most once and traverses only sealed intermediates. Each matching
  object or enum entry is a candidate, and a unique candidate resolves
  as a value of its own type when there is no competing ordinary value
  (REQ-8525). An unrelated name continues through ordinary resolution.
  The value lookup accepts locals, captured locals, fields, properties
  (including top-level and script properties), and enum entries.
  Functions and constructors do not compete or stop the value scope
  walk. An ordinary value whose type already satisfies the subject type
  wins. A distinct ordinary value whose known type is not a subtype of
  the expected type conflicts with an enum or sealed shorthand
  candidate; an unresolved ordinary value does not establish a conflict.
  For sealed shorthand, when the value lookup is empty, a visible
  classifier that denotes an object or companion value also competes.
  Classifier and enum-owner identities are compared in the current
  compilation view, so an import of the same leaf or an enclosing enum's
  own entry (such as inside an enum companion extension) is unambiguous.
  Multiple matching sealed objects also conflict. The check applies to
  single-segment conditions only. (REQ-5866)
- Compiler release: reported for a compiler from 2.3.0 on (SPC-0180).
- The sealed-object lookup follows the contract in `REQ-8525`, which
  includes the transitive subtype closure. The reference kotlinc
  resolves the name using the expected type as a qualifier, which can
  reject a bare transitive singleton name or report an ordinary type
  incompatibility in an arm for which Vlie finds competing sealed-object
  candidates. The fixtures retain both Vlie's required behavior and the
  compiler's recorded verdicts for these cases.
- Message:
  `"Context-sensitive resolution is ambiguous. Qualify the name explicitly, e.g. '{0}.{1}'."`
- Emission: inference
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`); FIR
  `CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY` (K2).

### K06017 AmbiguousContextArgument

- Trigger: `check_ambiguous_context_argument`
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`),
  invoked after selecting a bare, member, or ordinary extension call
  through a lambda receiver, counts for each of the resolved callee's
  `context_params` how many of the nearest enclosing function's or
  method's own `context_params` (`enclosing_context_params`) are
  subtypes of the required type via `SubtypeChecker`, and fires when
  more than one match. `context_params` are collected by
  `collect_kt_context_params` from `KtContextReceiverList`. A lambda
  shares its enclosing function's body; an anonymous-class method's
  clause and outer functions two or more levels away are not read; zero
  matches does not fire. (REQ-5867)
- Message:
  `"Ambiguous context argument: more than one context receiver matches. Disambiguate the context parameters."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`);
  FIR `AMBIGUOUS_CONTEXT_ARGUMENT`,
  `AMBIGUOUS_CALL_WITH_IMPLICIT_CONTEXT_RECEIVER` (Kotlin 2.4+).

### `quickfix` code actions

`K06001` and `K06004` offer the applicable `AddImport` actions described
in `SPC-0370`. Other diagnoses require selecting the intended symbol,
receiver, overload, or declaration; no single edit repairs every case.

### Conditions

Each named condition has a fixture that targets it (`REQ-9433`). The
kind states the branch, valid boundary, missing fact, classpath case,
recovery path, or language gate that the fixture checks (`REQ-3435`).

| Code     | Condition                                                    | Kind        | What the fixture shows                                                                                                                                    |
| -------- | ------------------------------------------------------------ | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K06001` | `type`                                                       | `fires`     | A named type reference has no matching classifier.                                                                                                        |
| `K06001` | `alias-of-unknown-type`                                      | `fires`     | No type declaration resolves for the alias of unknown type type position.                                                                                 |
| `K06001` | `unknown-type-in-function-type`                              | `fires`     | No type declaration resolves for the unknown type in function type type position.                                                                         |
| `K06001` | `alias-as-qualifier`                                         | `fires`     | No type declaration resolves for the alias as qualifier type position.                                                                                    |
| `K06001` | `alias-of-an-interface`                                      | `fires`     | No type declaration resolves for the alias of an interface type position.                                                                                 |
| `K06001` | `alias-of-the-superclass-companion`                          | `fires`     | No type declaration resolves for the alias of the superclass companion type position.                                                                     |
| `K06001` | `alias-through-a-subclass`                                   | `fires`     | No type declaration resolves for the alias through a subclass type position.                                                                              |
| `K06001` | `missing-alias`                                              | `fires`     | No type declaration resolves for the missing alias type position.                                                                                         |
| `K06001` | `no-second-report-for-the-null`                              | `fires`     | No type declaration resolves for the no second report for the null type position.                                                                         |
| `K06001` | `bounded-receiver-recovery-and-mismatch`                     | `fires`     | No type declaration resolves for the bounded receiver recovery and mismatch type position.                                                                |
| `K06001` | `call-tower-review-cascade`                                  | `recovery`  | Call tower review cascade preserves analysis of the other sites.                                                                                          |
| `K06001` | `cast-to-stdlib-type`                                        | `binary`    | Cast to stdlib type reads a declaration from the class path.                                                                                              |
| `K06001` | `cyclic-type-aliases`                                        | `fires`     | No type declaration resolves for the cyclic type aliases type position.                                                                                   |
| `K06001` | `imported-package-type-alias`                                | `near-miss` | The imported package type alias type position resolves to a valid classifier or type parameter.                                                           |
| `K06001` | `inherited-type-alias-as-supertype`                          | `near-miss` | The inherited type alias as supertype type position resolves to a valid classifier or type parameter.                                                     |
| `K06001` | `local-type-alias-names-a-type`                              | `near-miss` | The local type alias names a type type position resolves to a valid classifier or type parameter.                                                         |
| `K06001` | `long-type-alias-chain`                                      | `near-miss` | The long type alias chain type position resolves to a valid classifier or type parameter.                                                                 |
| `K06001` | `nested-imports`                                             | `near-miss` | The nested imports type position resolves to a valid classifier or type parameter.                                                                        |
| `K06001` | `package-qualified-type`                                     | `near-miss` | The package qualified type type position resolves to a valid classifier or type parameter.                                                                |
| `K06001` | `type-parameter-as-qualifier`                                | `fires`     | A type parameter qualifies no classifier, one nested in its bound included.                                                                               |
| `K06001` | `type-parameter-named-as-package`                            | `near-miss` | The package of a type parameter's name qualifies its classes.                                                                                             |
| `K06001` | `reference-through-a-generic-type`                           | `near-miss` | The reference through a generic type type position resolves to a valid classifier or type parameter.                                                      |
| `K06001` | `resolved-types`                                             | `near-miss` | The resolved types type position resolves to a valid classifier or type parameter.                                                                        |
| `K06001` | `syntax-error-in-type-position`                              | `recovery`  | A malformed type reports syntax errors; subsequent named type references still resolve or report independently.                                           |
| `K06001` | `type-alias-argument-and-nullability-are-kept`               | `near-miss` | The type alias argument and nullability are kept type position resolves to a valid classifier or type parameter.                                          |
| `K06001` | `type-alias-declaration-identity`                            | `near-miss` | The type alias declaration identity type position resolves to a valid classifier or type parameter.                                                       |
| `K06001` | `type-alias-expression-identity`                             | `near-miss` | The type alias expression identity type position resolves to a valid classifier or type parameter.                                                        |
| `K06001` | `failed-alias-in-use`                                        | `near-miss` | A use of a declared typealias whose own type does not resolve is not reported again.                                                                      |
| `K06001` | `typealias-recovery-resolves-nothing`                        | `recovery`  | Typealias recovery resolves nothing preserves analysis of the other sites.                                                                                |
| `K06001` | `unresolved-in-bound-and-receiver`                           | `fires`     | No type declaration resolves for the unresolved in bound and receiver type position.                                                                      |
| `K06001` | `unresolved-nullable-and-qualified`                          | `fires`     | No type declaration resolves for the unresolved nullable and qualified type position.                                                                     |
| `K06001` | `unresolved-supertype`                                       | `fires`     | No type declaration resolves for the unresolved supertype type position.                                                                                  |
| `K06001` | `nested-only-supertype`                                      | `fires`     | A supertype names an interface that only the body of its own class declares.                                                                              |
| `K06001` | `nested-only-bound`                                          | `fires`     | A type-parameter bound names an interface that only the body of its own class declares.                                                                   |
| `K06001` | `superclass-companion-class`                                 | `fires`     | A subclass names a class that the companion object of its superclass declares.                                                                            |
| `K06001` | `unresolved-type-alias-target`                               | `fires`     | No type declaration resolves for the unresolved type alias target type position.                                                                          |
| `K06001` | `unresolved-type-argument`                                   | `fires`     | No type declaration resolves for the unresolved type argument type position.                                                                              |
| `K06001` | `unresolved-type-in-cast-and-pattern`                        | `fires`     | No type declaration resolves for the unresolved type in cast and pattern type position.                                                                   |
| `K06001` | `unresolved-type-in-param-and-return`                        | `fires`     | No type declaration resolves for the unresolved type in param and return type position.                                                                   |
| `K06001` | `unresolved-type-in-property`                                | `fires`     | No type declaration resolves for the unresolved type in property type position.                                                                           |
| `K06001` | `unresolved-type-in-safe-cast`                               | `fires`     | No type declaration resolves for the unresolved type in safe cast type position.                                                                          |
| `K06001` | `context-sensitive-tested-type`                              | `gate`      | With the feature on, a tested name nested in the value's type resolves; other missing names don't.                                                        |
| `K06001` | -                                                            | `unknown`   | The missing type is the error itself; syntax without a named type head is handled by the parser.                                                          |
| `K06001` | `nested-only-bound`                                          | `fires`     | a bound that would only resolve through a member declared inside the class                                                                                |
| `K06001` | `nested-only-supertype`                                      | `fires`     | a supertype name declared only in the class body                                                                                                          |
| `K06001` | `superclass-companion-class`                                 | `fires`     | a class name available only inside the superclass companion                                                                                               |
| `K06001` | `unresolved-type`                                            | `fires`     | an operator declaration whose parameter type has no binding                                                                                               |
| `K06002` | `accessor-has-no-label`                                      | `fires`     | The requested return label is outside its lexical scope in the accessor has no label case.                                                                |
| `K06002` | `explicit-label-hides-the-callee`                            | `fires`     | The requested return label is outside its lexical scope in the explicit label hides the callee case.                                                      |
| `K06002` | `unknown-label`                                              | `fires`     | The requested return label is outside its lexical scope in the unknown label case.                                                                        |
| `K06002` | `explicit-label-suppresses-implicit`                         | `fires`     | The requested return label is outside its lexical scope in the explicit label suppresses implicit case.                                                   |
| `K06002` | `implicit-lambda-label-resolves`                             | `near-miss` | Implicit lambda label resolves leaves the reference or declaration free of this diagnostic.                                                               |
| `K06002` | `return-label-mismatch-on-receiver-call`                     | `fires`     | The requested return label is outside its lexical scope in the return label mismatch on receiver call case.                                               |
| `K06002` | `return-label-targets`                                       | `recovery`  | Return label targets preserves analysis of the other sites.                                                                                               |
| `K06002` | `unresolved-return-label`                                    | `fires`     | The requested return label is outside its lexical scope in the unresolved return label case.                                                              |
| `K06002` | `undeclared-label`                                           | `fires`     | A label that nothing declares reports here, not as a label that marks no function (`K19006`).                                                             |
| `K06002` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06002` | -                                                            | `unknown`   | The existence of a lexical label is the rule itself; no type or declaration resolution is required.                                                       |
| `K06002` | -                                                            | `binary`    | A return label is a lexical binding inside the current source body.                                                                                       |
| `K06002` | `undeclared-label`                                           | `fires`     | a return to a label with no declaration                                                                                                                   |
| `K06003` | `enum-entry-access`                                          | `near-miss` | Enum entry access leaves the reference or declaration free of this diagnostic.                                                                            |
| `K06003` | `in-param`                                                   | `fires`     | An enum constant appears in a param type position.                                                                                                        |
| `K06003` | `in-property`                                                | `fires`     | An enum constant appears in a property type position.                                                                                                     |
| `K06003` | `in-return`                                                  | `fires`     | An enum constant appears in a return type position.                                                                                                       |
| `K06003` | `enum-type-used-correctly`                                   | `near-miss` | Enum type used correctly leaves the reference or declaration free of this diagnostic.                                                                     |
| `K06003` | `binary-enum-type`                                           | `binary`    | A JDK enum itself is valid in a type position, and its entry is valid as a value.                                                                         |
| `K06003` | `unknown-enum`                                               | `unknown`   | The enum cannot resolve; only the underlying missing name or type is reported.                                                                            |
| `K06003` | `binary-entry`                                               | `binary`    | A class-file enum entry cannot be used as a type.                                                                                                         |
| `K06003` | `recovery-after-entry`                                       | `recovery`  | A bad enum entry type reports once and the subsequent valid enum type resolves.                                                                           |
| `K06003` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06004` | `alias-written-by-closure`                                   | fires       | An unstable copy guarded by a type test has no smart cast that would resolve the requested property.                                                      |
| `K06004` | `false-implication`                                          | fires       | The negated Boolean implication does not establish the type needed for the referenced member.                                                             |
| `K06004` | `unstable-qualified-alias`                                   | fires       | A type guard through a captured alias cannot narrow the property read needed to resolve a member.                                                         |
| `K06004` | `value`                                                      | `fires`     | A name in value position has no binding.                                                                                                                  |
| `K06004` | `compare-to`                                                 | `fires`     | The compare to operator convention has no matching callable.                                                                                              |
| `K06004` | `div`                                                        | `fires`     | The div operator convention has no matching callable.                                                                                                     |
| `K06004` | `get`                                                        | `fires`     | The get operator convention has no matching callable.                                                                                                     |
| `K06004` | `get-of-two-indices`                                         | `fires`     | The get of two indices operator convention has no matching callable.                                                                                      |
| `K06004` | `minus`                                                      | `fires`     | The minus operator convention has no matching callable.                                                                                                   |
| `K06004` | `not`                                                        | `fires`     | The not operator convention has no matching callable.                                                                                                     |
| `K06004` | `plus`                                                       | `fires`     | The plus operator convention has no matching callable.                                                                                                    |
| `K06004` | `plus-assign-and-plus`                                       | `fires`     | The plus assign and plus operator convention has no matching callable.                                                                                    |
| `K06004` | `postfix-inc`                                                | `fires`     | The postfix inc operator convention has no matching callable.                                                                                             |
| `K06004` | `prefix-dec`                                                 | `fires`     | The prefix dec operator convention has no matching callable.                                                                                              |
| `K06004` | `rem`                                                        | `fires`     | The rem operator convention has no matching callable.                                                                                                     |
| `K06004` | `set`                                                        | `fires`     | The set operator convention has no matching callable.                                                                                                     |
| `K06004` | `set-beside-get`                                             | `fires`     | The set beside get operator convention has no matching callable.                                                                                          |
| `K06004` | `set-of-two-indices`                                         | `fires`     | The set of two indices operator convention has no matching callable.                                                                                      |
| `K06004` | `times`                                                      | `fires`     | The times operator convention has no matching callable.                                                                                                   |
| `K06004` | `unary-minus`                                                | `fires`     | The unary minus operator convention has no matching callable.                                                                                             |
| `K06004` | `unary-plus`                                                 | `fires`     | The unary plus operator convention has no matching callable.                                                                                              |
| `K06004` | `value-written-back-without-set`                             | `fires`     | The value written back without set operator convention has no matching callable.                                                                          |
| `K06004` | `do-while-condition-reads-body-local`                        | `near-miss` | The do while condition reads body local lookup resolves in its applicable lexical or receiver scope.                                                      |
| `K06004` | `platform-only-function`                                     | `fires`     | The platform only function lookup has no binding in the applicable value or receiver scope.                                                               |
| `K06004` | `unresolved-member-on-entry-property`                        | `fires`     | The unresolved member on entry property lookup has no binding in the applicable value or receiver scope.                                                  |
| `K06004` | `default-import-of-another-receiver`                         | `fires`     | The default import of another receiver lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `missing-interface-static`                                   | `fires`     | The missing interface static lookup has no binding in the applicable value or receiver scope.                                                             |
| `K06004` | `unknown-property`                                           | `fires`     | The unknown property lookup has no binding in the applicable value or receiver scope.                                                                     |
| `K06004` | `unknown-receiver`                                           | `fires`     | The unknown receiver lookup has no binding in the applicable value or receiver scope.                                                                     |
| `K06004` | `call-on-unresolved-receiver`                                | `unknown`   | An unresolved receiver reports once; its subsequent member calls do not report additional missing members.                                                |
| `K06004` | `enum-constructor-property`                                  | `fires`     | The enum constructor property lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `enum-instance-property`                                     | `fires`     | The enum instance property lookup has no binding in the applicable value or receiver scope.                                                               |
| `K06004` | `extension-on-any`                                           | `fires`     | The extension on any lookup has no binding in the applicable value or receiver scope.                                                                     |
| `K06004` | `extension-on-instance`                                      | `fires`     | The extension on instance lookup has no binding in the applicable value or receiver scope.                                                                |
| `K06004` | `instance-function`                                          | `fires`     | The instance function lookup has no binding in the applicable value or receiver scope.                                                                    |
| `K06004` | `instance-function-beside-companion`                         | `fires`     | The instance function beside companion lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `instance-property`                                          | `fires`     | The instance property lookup has no binding in the applicable value or receiver scope.                                                                    |
| `K06004` | `instance-property-beside-companion`                         | `fires`     | The instance property beside companion lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `java-instance-field`                                        | `fires`     | The java instance field lookup has no binding in the applicable value or receiver scope.                                                                  |
| `K06004` | `java-instance-method`                                       | `fires`     | The java instance method lookup has no binding in the applicable value or receiver scope.                                                                 |
| `K06004` | `superclass-companion-function`                              | `fires`     | The superclass companion function lookup has no binding in the applicable value or receiver scope.                                                        |
| `K06004` | `superclass-companion-property`                              | `fires`     | The superclass companion property lookup has no binding in the applicable value or receiver scope.                                                        |
| `K06004` | `for-loop-iterator-without-steps`                            | `fires`     | A resolved iterator without hasNext and next reports both missing convention calls.                                                                       |
| `K06004` | `unresolved-in-default-import-lambda`                        | `fires`     | The unresolved in default import lambda lookup has no binding in the applicable value or receiver scope.                                                  |
| `K06004` | `missing-in-receiver-tower`                                  | `fires`     | The missing in receiver tower lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `missing-on-it`                                              | `fires`     | The missing on it lookup has no binding in the applicable value or receiver scope.                                                                        |
| `K06004` | `missing-on-labeled-outer-in-inner-class`                    | `fires`     | The missing on labeled outer in inner class lookup has no binding in the applicable value or receiver scope.                                              |
| `K06004` | `missing-on-labeled-receiver`                                | `fires`     | The missing on labeled receiver lookup has no binding in the applicable value or receiver scope.                                                          |
| `K06004` | `companion-nested-class`                                     | `fires`     | The companion nested class lookup has no binding in the applicable value or receiver scope.                                                               |
| `K06004` | `entry-without-companion`                                    | `fires`     | The entry without companion lookup has no binding in the applicable value or receiver scope.                                                              |
| `K06004` | `static-field-without-companion`                             | `fires`     | The static field without companion lookup has no binding in the applicable value or receiver scope.                                                       |
| `K06004` | `bare-entry`                                                 | `fires`     | An extension function of an enum class names an entry without its class.                                                                                  |
| `K06004` | `entry-on-an-instance`                                       | `fires`     | An enum entry is read through a value of the enum class.                                                                                                  |
| `K06004` | `unresolved-member`                                          | `fires`     | The unresolved member lookup has no binding in the applicable value or receiver scope.                                                                    |
| `K06004` | `cast-on-one-path-only`                                      | `fires`     | The cast on one path only lookup has no binding in the applicable value or receiver scope.                                                                |
| `K06004` | `disjunction-proves-nothing`                                 | `fires`     | The disjunction proves nothing lookup has no binding in the applicable value or receiver scope.                                                           |
| `K06004` | `safe-cast-proves-nothing`                                   | `fires`     | The safe cast proves nothing lookup has no binding in the applicable value or receiver scope.                                                             |
| `K06004` | `nested-safe-cast-proves-nothing`                            | `fires`     | A non-null result of a safe cast on another safe cast doesn't prove the outer type for the value.                                                         |
| `K06004` | `safe-cast-null-guard-escaped`                               | `fires`     | A null check of a safe-cast member proves nothing where its result can still be null.                                                                     |
| `K06004` | `safe-cast-selector-write`                                   | `fires`     | A write in the safe-call selector ends what its non-null result proves about the variable.                                                                |
| `K06004` | `excluded-subclass-member`                                   | `fires`     | The excluded subclass member lookup has no binding in the applicable value or receiver scope.                                                             |
| `K06004` | `nullable-bool-when-false-failed`                            | `fires`     | The nullable bool when false failed lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `nullable-bool-when-true-failed`                             | `fires`     | The nullable bool when true failed lookup has no binding in the applicable value or receiver scope.                                                       |
| `K06004` | `reified-nullable-bound-type-test`                           | `fires`     | The reified nullable bound type test lookup has no binding in the applicable value or receiver scope.                                                     |
| `K06004` | `reified-nullable-type-test`                                 | `fires`     | The reified nullable type test lookup has no binding in the applicable value or receiver scope.                                                           |
| `K06004` | `when-reified-nullable-type-test`                            | `fires`     | The when reified nullable type test lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `wrong-branch-returns-false`                                 | `fires`     | The wrong branch returns false lookup has no binding in the applicable value or receiver scope.                                                           |
| `K06004` | `wrong-branch-returns-not-null`                              | `fires`     | The wrong branch returns not null lookup has no binding in the applicable value or receiver scope.                                                        |
| `K06004` | `wrong-branch-returns-null`                                  | `fires`     | The wrong branch returns null lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `wrong-branch-returns-true`                                  | `fires`     | The wrong branch returns true lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `check-on-inner-label-only`                                  | `fires`     | The check on inner label only lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `check-on-inner-receiver-only`                               | `fires`     | The check on inner receiver only lookup has no binding in the applicable value or receiver scope.                                                         |
| `K06004` | `implicit-receiver-outside-type-check`                       | `fires`     | The implicit receiver outside type check lookup has no binding in the applicable value or receiver scope.                                                 |
| `K06004` | `one-branch`                                                 | `fires`     | The one branch lookup has no binding in the applicable value or receiver scope.                                                                           |
| `K06004` | `stated-type`                                                | `fires`     | The stated type lookup has no binding in the applicable value or receiver scope.                                                                          |
| `K06004` | `outside-the-class`                                          | `fires`     | The outside the class lookup has no binding in the applicable value or receiver scope.                                                                    |
| `K06004` | `outside-the-local-class`                                    | `fires`     | The outside the local class lookup has no binding in the applicable value or receiver scope.                                                              |
| `K06004` | `unresolved-receiver`                                        | `fires`     | The unresolved receiver lookup has no binding in the applicable value or receiver scope.                                                                  |
| `K06004` | `assignment-to-literal-receiver`                             | `near-miss` | The assignment to literal receiver lookup resolves in its applicable lexical or receiver scope.                                                           |
| `K06004` | `backtick-escaped-call-resolves-real-member`                 | `near-miss` | The backtick escaped call resolves real member lookup resolves in its applicable lexical or receiver scope.                                               |
| `K06004` | `backtick-names`                                             | `near-miss` | The backtick names lookup resolves in its applicable lexical or receiver scope.                                                                           |
| `K06004` | `bare-call-receiver`                                         | `fires`     | The bare call receiver lookup has no binding in the applicable value or receiver scope.                                                                   |
| `K06004` | `bare-call-scopes`                                           | `near-miss` | The bare call scopes lookup resolves in its applicable lexical or receiver scope.                                                                         |
| `K06004` | `bare-constructor-call-cross-file`                           | `near-miss` | The bare constructor call cross file lookup resolves in its applicable lexical or receiver scope.                                                         |
| `K06004` | `bare-constructor-call-same-file`                            | `near-miss` | The bare constructor call same file lookup resolves in its applicable lexical or receiver scope.                                                          |
| `K06004` | `bounded-receiver-recovery-and-mismatch`                     | `recovery`  | Bounded receiver recovery and mismatch preserves analysis of the other sites.                                                                             |
| `K06004` | `catch-parameter-and-this-in-template`                       | `near-miss` | The catch parameter and this in template lookup resolves in its applicable lexical or receiver scope.                                                     |
| `K06004` | `catch-parameter`                                            | `fires`     | The catch parameter lookup has no binding in the applicable value or receiver scope.                                                                      |
| `K06004` | `class-file-property-jvm-getter`                             | `binary`    | Class file property jvm getter reads a declaration from the class path.                                                                                   |
| `K06004` | `class-file-property-jvm-getter-siblings`                    | `binary`    | Class file property jvm getter siblings reads a declaration from the class path.                                                                          |
| `K06004` | `class-literal-java-property-types-as-class`                 | `near-miss` | The class literal java property types as class lookup resolves in its applicable lexical or receiver scope.                                               |
| `K06004` | `classpath-mapped-function-is-no-property`                   | `binary`    | Classpath mapped function is no property reads a declaration from the class path.                                                                         |
| `K06004` | `classpath-method-with-parameters-is-no-property`            | `binary`    | Classpath method with parameters is no property reads a declaration from the class path.                                                                  |
| `K06004` | `constructor-property-ref`                                   | `near-miss` | The constructor property ref lookup resolves in its applicable lexical or receiver scope.                                                                 |
| `K06004` | `lateinit-is-initialized-boolean-type`                       | `near-miss` | The `isInitialized` extension has type `Boolean` on a property reference and through an inferred companion getter.                                        |
| `K06004` | `context-param-ref`                                          | `near-miss` | The context param ref lookup resolves in its applicable lexical or receiver scope.                                                                        |
| `K06004` | `dsl-marker-hides-outer-receiver`                            | `fires`     | The dsl marker hides outer receiver lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `dsl-marker-in-nested-literals`                              | `fires`     | The dsl marker in nested literals lookup has no binding in the applicable value or receiver scope.                                                        |
| `K06004` | `enum-implicit-superclass-near-miss`                         | `fires`     | The enum implicit superclass near miss lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `enum-implicit-superclass-with-interfaces`                   | `near-miss` | The enum implicit superclass with interfaces lookup resolves in its applicable lexical or receiver scope.                                                 |
| `K06004` | `enum-lambda-receiver-does-not-expose-entries`               | `near-miss` | The enum lambda receiver does not expose entries lookup resolves in its applicable lexical or receiver scope.                                             |
| `K06004` | `java-enum-entries`                                          | `near-miss` | `entries` of a source or JDK Java enum resolves.                                                                                                          |
| `K06004` | `java-enum-entries-shadowed`                                 | `near-miss` | A static field `entries` of a Java enum resolves in place of the synthetic property.                                                                      |
| `K06004` | `every-body-is-analyzed`                                     | `recovery`  | Every body is analyzed preserves analysis of the other sites.                                                                                             |
| `K06004` | `explicit-import-beats-own-package-top-level`                | `near-miss` | The explicit import beats own package top level lookup resolves in its applicable lexical or receiver scope.                                              |
| `K06004` | `explicit-java-generic-overload-keeps-receiver`              | `fires`     | The explicit java generic overload keeps receiver lookup has no binding in the applicable value or receiver scope.                                        |
| `K06004` | `explicit-type-arg-bare-call-with-trailing-lambda-resolves`  | `near-miss` | The explicit type arg bare call with trailing lambda resolves lookup resolves in its applicable lexical or receiver scope.                                |
| `K06004` | `extension-function-value-call`                              | `fires`     | The extension function value call lookup has no binding in the applicable value or receiver scope.                                                        |
| `K06004` | `extension-property-on-nullable-receiver`                    | `fires`     | The extension property on nullable receiver lookup has no binding in the applicable value or receiver scope.                                              |
| `K06004` | `functions-take-no-part-in-name-reads`                       | `near-miss` | The functions take no part in name reads lookup resolves in its applicable lexical or receiver scope.                                                     |
| `K06004` | `generic-top-level-function-return-type-from-declaring-file` | `near-miss` | The generic top level function return type from declaring file lookup resolves in its applicable lexical or receiver scope.                               |
| `K06004` | `implicit-it-in-members-of-a-nested-class`                   | `fires`     | The implicit it in members of a nested class lookup has no binding in the applicable value or receiver scope.                                             |
| `K06004` | `implicit-it-of-the-innermost-lambda`                        | `near-miss` | The implicit it of the innermost lambda lookup resolves in its applicable lexical or receiver scope.                                                      |
| `K06004` | `implicit-it-ref`                                            | `near-miss` | The implicit it ref lookup resolves in its applicable lexical or receiver scope.                                                                          |
| `K06004` | `implicit-it-without-a-parameter`                            | `fires`     | The implicit it without a parameter lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `declared-parameter-leaves-no-it`                            | `fires`     | A lambda that names its parameter has no `it` to call on a receiver, as in `sink.it()`.                                                                   |
| `K06004` | `absent-package-member`                                      | `fires`     | A package declares nothing of the name a qualified read selects.                                                                                          |
| `K06004` | `absent-package-function`                                    | `fires`     | A package declares no callee of the name a qualified call selects.                                                                                        |
| `K06004` | `absent-package-segment`                                     | `fires`     | A qualifier segment that further names select from is no package.                                                                                         |
| `K06004` | `implicit-it-without-a-target`                               | `fires`     | The implicit it without a target lookup has no binding in the applicable value or receiver scope.                                                         |
| `K06004` | `implicit-it-without-a-target-is-the-outer-one`              | `near-miss` | The implicit it without a target is the outer one lookup resolves in its applicable lexical or receiver scope.                                            |
| `K06004` | `implicit-string-repeat`                                     | `near-miss` | The implicit string repeat lookup resolves in its applicable lexical or receiver scope.                                                                   |
| `K06004` | `in-body-calls-resolve-to-members`                           | `near-miss` | The in body calls resolve to members lookup resolves in its applicable lexical or receiver scope.                                                         |
| `K06004` | `inherited-java-getter-by-bare-name`                         | `near-miss` | The inherited java getter by bare name lookup resolves in its applicable lexical or receiver scope.                                                       |
| `K06004` | `init-block-sees-constructor-parameters`                     | `near-miss` | Constructor parameters remain visible in initializer blocks.                                                                                              |
| `K06004` | `init-block-constructor-parameters-amid-errors`              | `recovery`  | Constructor parameters resolve in initializer blocks containing unrelated type and flow errors.                                                           |
| `K06004` | `java-class-inherits-mapped-members`                         | `fires`     | The java class inherits mapped members lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `java-classpath-getters-as-properties`                       | `binary`    | Java classpath getters as properties reads a declaration from the class path.                                                                             |
| `K06004` | `java-interface-static-path-of`                              | `binary`    | Java interface static path of reads a declaration from the class path.                                                                                    |
| `K06004` | `java-members-of-mapped-types`                               | `binary`    | Java members of mapped types reads a declaration from the class path.                                                                                     |
| `K06004` | `java-property-comes-before-an-extension`                    | `near-miss` | The java property comes before an extension lookup resolves in its applicable lexical or receiver scope.                                                  |
| `K06004` | `java-property-over-private-field`                           | `near-miss` | The java property over private field lookup resolves in its applicable lexical or receiver scope.                                                         |
| `K06004` | `java-property-pairs-with-open-nullness`                     | `near-miss` | The java property pairs with open nullness lookup resolves in its applicable lexical or receiver scope.                                                   |
| `K06004` | `java-static-field-does-not-hide-inherited-instance-field`   | `near-miss` | The java static field does not hide inherited instance field lookup resolves in its applicable lexical or receiver scope.                                 |
| `K06004` | `java-static-field-does-not-shadow-synthetic-property`       | `near-miss` | The java static field does not shadow synthetic property lookup resolves in its applicable lexical or receiver scope.                                     |
| `K06004` | `java-static-field-instance-access-siblings`                 | `fires`     | The java static field instance access siblings lookup has no binding in the applicable value or receiver scope.                                           |
| `K06004` | `kotlin-override-of-java-getter-as-property`                 | `near-miss` | The kotlin override of java getter as property lookup resolves in its applicable lexical or receiver scope.                                               |
| `K06004` | `library-functions-under-jvm-names`                          | `binary`    | Library functions under jvm names reads a declaration from the class path.                                                                                |
| `K06004` | `library-type-alias-member-use`                              | `binary`    | Library type alias member use reads a declaration from the class path.                                                                                    |
| `K06004` | `library-type-alias-unknown-member`                          | `binary`    | Library type alias unknown member reads a declaration from the class path.                                                                                |
| `K06004` | `classpath-function-contract`                                | `binary`    | A `returns` contract read from the metadata of a class file gives the caller's value the implied type.                                                    |
| `K06004` | `local-class-constructors`                                   | `near-miss` | The local class constructors lookup resolves in its applicable lexical or receiver scope.                                                                 |
| `K06004` | `local-class-scope-is-its-block`                             | `fires`     | The local class scope is its block lookup has no binding in the applicable value or receiver scope.                                                       |
| `K06004` | `local-declarations-before-members`                          | `near-miss` | The local declarations before members lookup resolves in its applicable lexical or receiver scope.                                                        |
| `K06004` | `local-function-does-not-hide-variable`                      | `near-miss` | The local function does not hide variable lookup resolves in its applicable lexical or receiver scope.                                                    |
| `K06004` | `local-vararg-functions-read-an-array`                       | `near-miss` | The local vararg functions read an array lookup resolves in its applicable lexical or receiver scope.                                                     |
| `K06004` | `locals-of-sibling-and-nested-scopes`                        | `near-miss` | The locals of sibling and nested scopes lookup resolves in its applicable lexical or receiver scope.                                                      |
| `K06004` | `mapped-array-list-map`                                      | `near-miss` | The mapped array list map lookup resolves in its applicable lexical or receiver scope.                                                                    |
| `K06004` | `mapped-java-property-on-source-subclass`                    | `near-miss` | The mapped java property on source subclass lookup resolves in its applicable lexical or receiver scope.                                                  |
| `K06004` | `mapped-members-in-nested-java-subclass`                     | `fires`     | The mapped members in nested java subclass lookup has no binding in the applicable value or receiver scope.                                               |
| `K06004` | `mapped-members-through-kotlin-exception-class`              | `fires`     | The mapped members through kotlin exception class lookup has no binding in the applicable value or receiver scope.                                        |
| `K06004` | `mapped-properties-in-java-subclass-bodies`                  | `fires`     | The mapped properties in java subclass bodies lookup has no binding in the applicable value or receiver scope.                                            |
| `K06004` | `member-function-does-not-hide-property`                     | `near-miss` | The member function does not hide property lookup resolves in its applicable lexical or receiver scope.                                                   |
| `K06004` | `member-function-does-not-hide-property-type`                | `fires`     | The member function does not hide property type lookup has no binding in the applicable value or receiver scope.                                          |
| `K06004` | `nested-class-constructor-calls`                             | `fires`     | The nested class constructor calls lookup has no binding in the applicable value or receiver scope.                                                       |
| `K06004` | `nullable-java-generic-call-chain-direct`                    | `near-miss` | The nullable java generic call chain direct lookup resolves in its applicable lexical or receiver scope.                                                  |
| `K06004` | `nullable-java-generic-call-chain-finally`                   | `near-miss` | The nullable java generic call chain finally lookup resolves in its applicable lexical or receiver scope.                                                 |
| `K06004` | `overridden-function-property-shadows-super`                 | `near-miss` | The overridden function property shadows super lookup resolves in its applicable lexical or receiver scope.                                               |
| `K06004` | `primitive-receiver-properties`                              | `near-miss` | The primitive receiver properties lookup resolves in its applicable lexical or receiver scope.                                                            |
| `K06004` | `primitive-receiver-property-type`                           | `near-miss` | The primitive receiver property type lookup resolves in its applicable lexical or receiver scope.                                                         |
| `K06004` | `qualified-call-beside-same-named-value`                     | `near-miss` | The qualified call beside same named value lookup resolves in its applicable lexical or receiver scope.                                                   |
| `K06004` | `read-of-unfit-extension-function`                           | `fires`     | The read of unfit extension function lookup has no binding in the applicable value or receiver scope.                                                     |
| `K06004` | `receiver-tower`                                             | `near-miss` | The receiver tower lookup resolves in its applicable lexical or receiver scope.                                                                           |
| `K06004` | `receivers-around-local-class`                               | `near-miss` | The receivers around local class lookup resolves in its applicable lexical or receiver scope.                                                             |
| `K06004` | `resolved-call`                                              | `near-miss` | The resolved call lookup resolves in its applicable lexical or receiver scope.                                                                            |
| `K06004` | `sealed-when-transitive-leaf`                                | `near-miss` | A bare name resolves to a singleton object through sealed intermediates with context-sensitive resolution enabled.                                        |
| `K06004` | `sealed-when-unrelated-leaf`                                 | `fires`     | The sealed when unrelated leaf lookup has no binding in the applicable value or receiver scope.                                                           |
| `K06004` | `sequence-map-to-list`                                       | `near-miss` | The sequence map to list lookup resolves in its applicable lexical or receiver scope.                                                                     |
| `K06004` | `star-import-of-class`                                       | `fires`     | A class star import does not expose instance methods or properties.                                                                                       |
| `K06004` | `star-import-preserves-other-bindings`                       | `near-miss` | A class star import exposes nested classes and leaves other imported functions and local declarations available.                                          |
| `K06004` | `template-name-references`                                   | `near-miss` | The template name references lookup resolves in its applicable lexical or receiver scope.                                                                 |
| `K06004` | `top-level-property-ref`                                     | `near-miss` | The top level property ref lookup resolves in its applicable lexical or receiver scope.                                                                   |
| `K06004` | `type-alias-member-use`                                      | `near-miss` | The type alias member use lookup resolves in its applicable lexical or receiver scope.                                                                    |
| `K06004` | `type-parameter-beside-function-of-its-name-is-no-value`     | `near-miss` | The type parameter beside function of its name is no value lookup resolves in its applicable lexical or receiver scope.                                   |
| `K06004` | `companion-and-package-qualified-calls`                      | `near-miss` | The companion and package qualified calls lookup resolves in its applicable lexical or receiver scope.                                                    |
| `K06004` | `cast-statement`                                             | `near-miss` | A completed cast of a parameter gives the code after it the members of the target type.                                                                   |
| `K06004` | `cast-of-stable-member`                                      | `near-miss` | A completed cast of a stable member property, bare or through `this`, gives its later reads the target type.                                              |
| `K06004` | `safe-cast-null-guard`                                       | `near-miss` | A null check of a safe-cast member that returns gives the value the target type after it.                                                                 |
| `K06004` | `safe-cast-null-origins`                                     | `near-miss` | A null check through a safe cast proves a nullable value non-null and of the target type.                                                                 |
| `K06004` | `safe-cast-non-null-proofs`                                  | `near-miss` | An equality, `!!`, `requireNotNull`, `checkNotNull` or `when` proves a safe cast, and a nested one its inner type.                                        |
| `K06004` | `safe-cast-elvis-write`                                      | `near-miss` | A write in the selector before `?: return` keeps the target type that the safe cast proves.                                                               |
| `K06004` | `source-function-contract`                                   | `near-miss` | A `returns` contract of a source function gives the caller's value the implied type.                                                                      |
| `K06004` | `generic-getter-contract`                                    | `near-miss` | A getter contract of a generic extension property gives the receiver the implied type with its arguments.                                                 |
| `K06004` | `multiplatform-getter-contract`                              | `near-miss` | A getter contract in a common module applies to a read in the platform module.                                                                            |
| `K06004` | `unresolved-bare-name`                                       | `fires`     | The unresolved bare name lookup has no binding in the applicable value or receiver scope.                                                                 |
| `K06004` | `unresolved-callee-bare`                                     | `fires`     | The unresolved callee bare lookup has no binding in the applicable value or receiver scope.                                                               |
| `K06004` | `unresolved-callee-in-expression`                            | `fires`     | The unresolved callee in expression lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `unresolved-dotted-receiver`                                 | `fires`     | The first segment of a qualified access is missing; the selector adds no second report.                                                                   |
| `K06004` | `unresolved-facade-class-name`                               | `fires`     | The unresolved facade class name lookup has no binding in the applicable value or receiver scope.                                                         |
| `K06004` | `unresolved-generic-java-getter-as-property`                 | `fires`     | The unresolved generic java getter as property lookup has no binding in the applicable value or receiver scope.                                           |
| `K06004` | `unresolved-local-outside-its-declaring-scope`               | `fires`     | The unresolved local outside its declaring scope lookup has no binding in the applicable value or receiver scope.                                         |
| `K06004` | `unresolved-member-access`                                   | `fires`     | The unresolved member access lookup has no binding in the applicable value or receiver scope.                                                             |
| `K06004` | `unresolved-member-call`                                     | `fires`     | The unresolved member call lookup has no binding in the applicable value or receiver scope.                                                               |
| `K06004` | `open-argument-from-other-branch`                            | `fires`     | A type argument one branch leaves open comes from the others, so a missing member of it is reported.                                                      |
| `K06004` | `unresolved-member-of-class-name`                            | `fires`     | The unresolved member of class name lookup has no binding in the applicable value or receiver scope.                                                      |
| `K06004` | `unresolved-member-of-interface-name`                        | `fires`     | The unresolved member of interface name lookup has no binding in the applicable value or receiver scope.                                                  |
| `K06004` | `unresolved-name-in-member-delegate`                         | `fires`     | The unresolved name in member delegate lookup has no binding in the applicable value or receiver scope.                                                   |
| `K06004` | `unresolved-name-in-script`                                  | `fires`     | The unresolved name in script lookup has no binding in the applicable value or receiver scope.                                                            |
| `K06004` | `in-string-template`                                         | `fires`     | The in string template lookup has no binding in the applicable value or receiver scope.                                                                   |
| `K06004` | `unresolved-static-getter-as-property`                       | `fires`     | The unresolved static getter as property lookup has no binding in the applicable value or receiver scope.                                                 |
| `K06004` | `unresolved-type-in-property`                                | `fires`     | The unresolved type in property lookup has no binding in the applicable value or receiver scope.                                                          |
| `K06004` | `val-initializer-does-not-see-own-binding`                   | `near-miss` | The val initializer does not see own binding lookup resolves in its applicable lexical or receiver scope.                                                 |
| `K06004` | `missing-callable-reference`                                 | `fires`     | An unqualified callable reference has no resolved function, property, or constructor declaration.                                                         |
| `K06004` | `missing-qualified-callable-reference`                       | `fires`     | A fully resolved receiver has no matching callable-reference member.                                                                                      |
| `K06004` | `missing-source-class-callable-reference`                    | `fires`     | A resolved source class has no member matching the callable reference.                                                                                    |
| `K06004` | `callable-reference-function-receiver`                       | `near-miss` | A function value has a valid reference to its `invoke` member.                                                                                            |
| `K06004` | `nested-mapping-receivers`                                   | `near-miss` | Nested mapping callbacks, a guarded platform value, and a delegated function interface resolve their selected members.                                    |
| `K06004` | `callable-reference-type-parameter`                          | `near-miss` | A value of a bounded type parameter has a valid member reference.                                                                                         |
| `K06004` | `callable-reference-primitive-receiver`                      | `near-miss` | A primitive value has a valid reference to its `toString` member.                                                                                         |
| `K06004` | `callable-reference-implicit-type-parameter`                 | `near-miss` | An unqualified reference names a member of its bounded implicit receiver.                                                                                 |
| `K06004` | `callable-reference-inferred-receiver`                       | `unknown`   | A callable reference inside a postponed lambda may have an unsolved receiver type while candidates are collected.                                         |
| `K06004` | `callable-reference-intersection-receiver`                   | `near-miss` | A smart-cast intersection allows a reference to a member of one component.                                                                                |
| `K06004` | `callable-reference-array-receiver`                          | `near-miss` | An array value can reference a member through its applied class view.                                                                                     |
| `K06004` | `callable-reference-local-extension`                         | `near-miss` | A visible local extension function supplies a valid callable-reference name.                                                                              |
| `K06004` | `member-reference-on-receiver`                               | `fires`     | A reference to a member or a property is called on a receiver as an extension.                                                                            |
| `K06004` | `reflection-member`                                          | `near-miss` | A member of the reflection class of a callable reference resolves.                                                                                        |
| `K06004` | `stored-extension-reference`                                 | `near-miss` | A stored extension reference has its reflection members and is called on a receiver.                                                                      |
| `K06004` | `disabled-context-shorthand`                                 | `gate`      | An unqualified enum entry is unresolved without the context-sensitive resolution feature.                                                                 |
| `K06004` | `enabled-context-shorthand`                                  | `gate`      | The same enum entry resolves with the feature enabled.                                                                                                    |
| `K06004` | `bare-entry`                                                 | `fires`     | an enum entry used as a bare member of an instance receiver                                                                                               |
| `K06004` | `cast-of-stable-member`                                      | `near-miss` | cast of stable member                                                                                                                                     |
| `K06004` | `cast-statement`                                             | `near-miss` | cast statement                                                                                                                                            |
| `K06004` | `classpath-function-contract`                                | `near-miss` | classpath function contract                                                                                                                               |
| `K06004` | `declared-parameter-leaves-no-it`                            | `fires`     | a lambda with an explicit parameter has no implicit `it` binding                                                                                          |
| `K06004` | `entry-on-an-instance`                                       | `fires`     | an enum entry selected through an instance instead of the enum type                                                                                       |
| `K06004` | `generic-getter-contract`                                    | `near-miss` | generic getter contract                                                                                                                                   |
| `K06004` | `java-enum-entries`                                          | `near-miss` | the Kotlin `entries` property of a Java enum                                                                                                              |
| `K06004` | `java-enum-entries-shadowed`                                 | `near-miss` | a Java enum with a field named `entries`                                                                                                                  |
| `K06004` | `multiplatform-getter-contract`                              | `near-miss` | multiplatform getter contract                                                                                                                             |
| `K06004` | `nested-safe-cast-proves-nothing`                            | `fires`     | nested safe cast proves nothing                                                                                                                           |
| `K06004` | `open-argument-from-other-branch`                            | `fires`     | a member missing from a joined type argument determined by another branch                                                                                 |
| `K06004` | `safe-cast-elvis-write`                                      | `near-miss` | safe cast elvis write                                                                                                                                     |
| `K06004` | `safe-cast-non-null-proofs`                                  | `near-miss` | safe cast non null proofs                                                                                                                                 |
| `K06004` | `safe-cast-null-guard`                                       | `near-miss` | safe cast null guard                                                                                                                                      |
| `K06004` | `safe-cast-null-guard-escaped`                               | `fires`     | a safe-cast null guard with an escaped or changed value                                                                                                   |
| `K06004` | `safe-cast-null-origins`                                     | `near-miss` | safe cast null origins                                                                                                                                    |
| `K06004` | `safe-cast-selector-write`                                   | `fires`     | a write through a safe-cast selector followed by a member use                                                                                             |
| `K06004` | `source-function-contract`                                   | `near-miss` | source function contract                                                                                                                                  |
| `K06004` | `unresolved-operand`                                         | `fires`     | an operand whose value name has no binding                                                                                                                |
| `K06004` | `missing-plugin-member`                                      | fires       | A missing member of a typed plugin receiver remains unresolved.                                                                                           |
| `K06004` | `dataframe-plugin-inactive`                                  | fires       | A generated column is unresolved when the DataFrame compiler plugin is inactive.                                                                          |
| `K06004` | `missing-sequence-member`                                    | fires       | A missing member of a typed sequence callback parameter remains unresolved.                                                                               |
| `K06004` | `f-bounded-client-builder-chain`                             | fires       | A missing member of the fully typed result of a generic builder chain remains unresolved.                                                                 |
| `K06004` | `recursive-path-extension-after-partition`                   | fires       | A path receiver cannot reach a nonexistent extension, while its declared recursive extension remains applicable inside the partitioned collection lambda. |
| `K06004` | `mapped-jvm-super-only-members`                              | fires       | Ordinary calls cannot select JVM members only eligible for overriding and super access.                                                                   |
| `K06004` | `binary-reflection-receiver`                                 | `near-miss` | Binary reflection extensions supply the result type of a reified class literal or callable reference.                                                     |
| `K06004` | `reified-class-reference-receiver`                           | `near-miss` | A reified type parameter supplies its parameterized class reference to a receiver lambda.                                                                 |
| `K06004` | `binary-dollar-class-alias`                                  | `near-miss` | A static-member import and a classifier import share an alias, and a binary class name ending in a dollar sign supplies the value receiver.               |
| `K06004` | `binary-and-bounded-receiver-members`                        | `near-miss` | Inherited binary members and overloads of every class bound resolve through a typed receiver.                                                             |
| `K06004` | `explicit-java-object-monitor`                               | `near-miss` | Monitor methods resolve on a written or inferred Java Object receiver.                                                                                    |
| `K06004` | `java-annotation-element-property`                           | `near-miss` | A Java annotation element resolves as a property of the annotation instance.                                                                              |
| `K06004` | `missing-flexible-array-member`                              | `fires`     | A platform array receiver has no member with the written name.                                                                                            |
| `K06004` | `monitor-absent-on-kotlin-types`                             | `fires`     | A Kotlin Any or String receiver does not expose Java Object monitor methods.                                                                              |
| `K06004` | `typed-context-parameter-bindings`                           | `near-miss` | A named context binding supplies its declared type to receiver and overload inference.                                                                    |
| `K06004` | `typed-context-parameter-invalid`                            | `fires`     | A context binding has no member matching the selected name.                                                                                               |
| `K06004` | `binary-context-parameter-extensions`                        | `near-miss` | A compatible context and typed receiver allow a binary extension call or property.                                                                        |
| `K06004` | `anonymous-supertype-argument-classifier`                    | `near-miss` | An object literal superclass argument can construct an inherited nested classifier.                                                                       |
| `K06004` | `unavailable-anonymous-classifier`                           | `fires`     | A classifier unavailable in the superclass argument scope remains unresolved.                                                                             |
| `K06004` | `nested-sealed-class-reference-across-compilations`          | `near-miss` | A nested sealed class literal exposes reflection members in a test compilation.                                                                           |
| `K06004` | `unknown-kclass-member`                                      | `fires`     | An absent reflection member is unresolved.                                                                                                                |
| `K06004` | `composite-phase-smart-cast`                                 | `fires`     | A phase member is unresolved without the compatible receiver refinement.                                                                                  |
| `K06004` | `binary-dsl-missing`                                         | `fires`     | A typed receiver of a binary DSL container callback lacks the written member.                                                                             |
| `K06004` | `lambda-receiver-smart-cast`                                 | `fires`     | A receiver member requiring a smart cast is absent without the cast.                                                                                      |
| `K06004` | `unstable-copy-unresolved`                                   | fires       | An inferred copy of an unstable property has its declared type and lacks members that require the rejected smart cast.                                    |
| `K06004` | `local-overloaded-extension-smart-cast-receiver`             | `near-miss` | A local overloaded extension resolves on the refined enclosing receiver inside a receiver lambda.                                                         |
| `K06004` | `nested-member-extension-field`                              | `near-miss` | A member extension of the outer receiver is visible inside a nested receiver lambda.                                                                      |
| `K06004` | `same-named-threadlocal-extension`                           | `near-miss` | A bare property with the extension function name remains the receiver for ThreadLocal access.                                                             |
| `K06004` | `nested-sam-resolver-result`                                 | `near-miss` | The member type names a nested functional interface and its selected method exposes the nested result class.                                              |
| `K06004` | `pcla-related-variables-resolve-member`                      | `near-miss` | Related builder type parameters give the receiver a member-bearing type.                                                                                  |
| `K06004` | `pcla-related-variables-wrong-member`                        | `fires`     | Related builder type parameters resolve the receiver to a type that has no written member.                                                                |
| `K06004` | `pcla-constructor-inferred-receiver`                         | `fires`     | A constructor argument fixes the receiver to a type that lacks the written member.                                                                        |
| `K06004` | `pcla-constructor-resolves-receiver`                         | `near-miss` | A constructor argument gives the receiver a member-bearing type.                                                                                          |
| `K06004` | `pcla-body-receiver-fixation`                                | `near-miss` | Assignment, preceding callback results and operator selection allow subsequent member lookup on the fixed type.                                           |
| `K06004` | `pcla-delegate-fixed-member`                                 | fires       | A resolved delegate convention fixes the builder type, which lacks the later member.                                                                      |
| `K06004` | `pcla-variant-receiver-fixed-member`                         | fires       | A variant extension receiver supplies a bound that fixes the builder result, which lacks the written member.                                              |
| `K06004` | `pcla-nested-callback-input`                                 | near-miss   | Ground callback inputs and receivers before resolving their members, including SAM callbacks.                                                             |
| `K06004` | `pcla-nested-callback-input-before-late-bounds`              | fires       | A callback's input type lacks the property before a later bound narrows the enclosing variable.                                                           |
| `K06004` | `known-callback-top-member`                                  | fires       | A known Any callback parameter or receiver lacks the selected property.                                                                                   |
| `K06004` | `pcla-unfixed-missing-member`                                | `fires`     | A member missing from an unfixed receiver reports at the selector.                                                                                        |
| `K06004` | `pcla-value-parameter-inferred-receiver`                     | `fires`     | A callback value parameter gives a receiver that lacks the written member.                                                                                |
| `K06004` | `pcla-value-parameter-resolves-receiver`                     | `near-miss` | A callback value parameter gives the receiver a member-bearing type.                                                                                      |
| `K06004` | `for-iterator-report-site`                                   | `fires`     | A `for`-loop iterable without an `iterator()` convention reports at the iterable expression via `report_sites`.                                           |
| `K06004` | `lambda-destructuring-comment-newline`                       | `fires`     | A destructured lambda parameter with comments and newlines in its type annotation reports a missing component convention at the parameter span.           |
| `K06006` | `classifier-in-parentheses-is-a-qualifier`                   | `near-miss` | The classifier in parentheses is a qualifier access uses a valid classifier qualifier.                                                                    |
| `K06006` | `nested-class-constructor-calls`                             | `recovery`  | Nested class constructor calls preserves analysis of the other sites.                                                                                     |
| `K06006` | `nested-class-static-chain`                                  | `near-miss` | The nested class static chain access uses a valid classifier qualifier.                                                                                   |
| `K06006` | `nested-class-via-instance`                                  | `fires`     | A nested classifier is qualified through a value in the nested class via instance expression.                                                             |
| `K06006` | `call`                                                       | `fires`     | A nested class is constructed through an instance receiver.                                                                                               |
| `K06006` | `local`                                                      | `fires`     | A local variable is used to qualify a nested class.                                                                                                       |
| `K06006` | `nested-class-via-parameter-instance`                        | `fires`     | A nested classifier is qualified through a value in the nested class via parameter instance expression.                                                   |
| `K06006` | `nested-class-via-this-instance`                             | `fires`     | A nested classifier is qualified through a value in the nested class via this instance expression.                                                        |
| `K06006` | `nested-class-via-type-name`                                 | `near-miss` | The nested class via type name access uses a valid classifier qualifier.                                                                                  |
| `K06006` | `qualified-nested-class-calls-are-flagged`                   | `near-miss` | The qualified nested class calls are flagged access uses a valid classifier qualifier.                                                                    |
| `K06006` | `qualified-nested-class-constructor-calls`                   | `near-miss` | The qualified nested class constructor calls access uses a valid classifier qualifier.                                                                    |
| `K06006` | `binary-class-qualifier`                                     | `binary`    | A JDK nested class constructor is qualified with the declaring classifier.                                                                                |
| `K06006` | `unknown-receiver`                                           | `unknown`   | The receiver cannot resolve; only the underlying missing name or type is reported.                                                                        |
| `K06006` | `binary-instance`                                            | `binary`    | A JDK nested class constructor is selected through an instance of the declaring class.                                                                    |
| `K06006` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06007` | `entry-beside-companion`                                     | `fires`     | The entry beside companion call finds a value with no applicable invoke function.                                                                         |
| `K06007` | `bare-call-prefers-java-property-over-function`              | `near-miss` | The bare call prefers java property over function call finds an invokable value or applicable function.                                                   |
| `K06007` | `call-through-java-property`                                 | `near-miss` | The call through java property call finds an invokable value or applicable function.                                                                      |
| `K06007` | `call-through-overridden-java-property`                      | `near-miss` | The call through overridden java property call finds an invokable value or applicable function.                                                           |
| `K06007` | `function-typed-property-call`                               | `near-miss` | The function typed property call call finds an invokable value or applicable function.                                                                    |
| `K06007` | `invoke-lambda`                                              | `near-miss` | The invoke lambda call finds an invokable value or applicable function.                                                                                   |
| `K06007` | `invoke-non-callable-boolean`                                | `binary`    | Invoke non callable boolean reads a declaration from the class path.                                                                                      |
| `K06007` | `invoke-non-callable-int`                                    | `binary`    | Invoke non callable int reads a declaration from the class path.                                                                                          |
| `K06007` | `invoke-non-callable-local-val`                              | `fires`     | The invoke non callable local val call finds a value with no applicable invoke function.                                                                  |
| `K06007` | `invoke-non-callable-string`                                 | `binary`    | Invoke non callable string reads a declaration from the class path.                                                                                       |
| `K06007` | `invoke-on-values`                                           | `near-miss` | The invoke on values call finds an invokable value or applicable function.                                                                                |
| `K06007` | `invoke-user-class-no-invoke`                                | `fires`     | The invoke user class no invoke call finds a value with no applicable invoke function.                                                                    |
| `K06007` | `invoke-user-class-with-invoke`                              | `near-miss` | The invoke user class with invoke call finds an invokable value or applicable function.                                                                   |
| `K06007` | `non-invokable-value-does-not-hide-function`                 | `near-miss` | The non invokable value does not hide function call finds an invokable value or applicable function.                                                      |
| `K06007` | `parenthesized-invoke`                                       | `near-miss` | The parenthesized invoke call finds an invokable value or applicable function.                                                                            |
| `K06007` | `property-that-cant-be-invoked`                              | `fires`     | The property that cant be invoked call finds a value with no applicable invoke function.                                                                  |
| `K06007` | `value-callee`                                               | `fires`     | A smart cast to a callable type doesn't reach the same property of another receiver.                                                                      |
| `K06007` | `uncallable-local-hides-no-function`                         | `near-miss` | The uncallable local hides no function call finds an invokable value or applicable function.                                                              |
| `K06007` | `values-whose-invoke-takes-no-lambda-hide-no-function`       | `fires`     | The values whose invoke takes no lambda hide no function call finds a value with no applicable invoke function.                                           |
| `K06007` | `values-with-no-invoke-hide-no-function`                     | `fires`     | The values with no invoke hide no function call finds a value with no applicable invoke function.                                                         |
| `K06007` | `values-with-no-invoke-hide-no-receiver-function`            | `fires`     | The values with no invoke hide no receiver function call finds a value with no applicable invoke function.                                                |
| `K06007` | `unknown-callee-type`                                        | `unknown`   | The callee type cannot resolve; only the underlying missing name or type is reported.                                                                     |
| `K06007` | `recovery-after-non-callable`                                | `recovery`  | A non-callable value reports once while subsequent extension-function values still resolve.                                                               |
| `K06007` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06007` | `value-callee`                                               | `fires`     | an attempted call through a value of the receiver that supplies it                                                                                        |
| `K06008` | `comparison`                                                 | `fires`     | Equally applicable candidates compete for the comparison operator or assignment convention.                                                               |
| `K06008` | `contains`                                                   | `fires`     | Equally applicable candidates compete for the contains operator or assignment convention.                                                                 |
| `K06008` | `equally-specific-extensions`                                | `fires`     | Two overloads with the same applicable extension receiver and equally specific signatures have no unique winner.                                          |
| `K06008` | `extension-receivers`                                        | `fires`     | Equally applicable candidates compete for the extension receivers operator or assignment convention.                                                      |
| `K06008` | `extensions`                                                 | `fires`     | Equally applicable candidates compete for the extensions operator or assignment convention.                                                               |
| `K06008` | `get`                                                        | `fires`     | Equally applicable candidates compete for the get operator or assignment convention.                                                                      |
| `K06008` | `get-of-two-indices`                                         | `fires`     | Equally applicable candidates compete for the get of two indices operator or assignment convention.                                                       |
| `K06008` | `members-hide-the-exact-extension`                           | `fires`     | Equally applicable candidates compete for the members hide the exact extension operator or assignment convention.                                         |
| `K06008` | `minus-assign`                                               | `fires`     | Equally applicable candidates compete for the minus assign operator or assignment convention.                                                             |
| `K06008` | `range`                                                      | `fires`     | Equally applicable candidates compete for the range operator or assignment convention.                                                                    |
| `K06008` | `set`                                                        | `fires`     | Equally applicable candidates compete for the set operator or assignment convention.                                                                      |
| `K06008` | `array-element`                                              | `fires`     | Equally applicable candidates compete for the array element operator or assignment convention.                                                            |
| `K06008` | `property`                                                   | `fires`     | Equally applicable candidates compete for the property operator or assignment convention.                                                                 |
| `K06008` | `stored-through-set`                                         | `fires`     | Equally applicable candidates compete for the stored through set operator or assignment convention.                                                       |
| `K06008` | `variable`                                                   | `fires`     | Equally applicable candidates compete for the variable operator or assignment convention.                                                                 |
| `K06008` | `bare-member-call-beats-extension-and-java-getter`           | `near-miss` | The bare member call beats extension and java getter call selects a unique best candidate.                                                                |
| `K06008` | `call-tower-priority`                                        | `near-miss` | The call tower priority call selects a unique best candidate.                                                                                             |
| `K06008` | `call-tower-review-ambiguity`                                | `fires`     | The call tower review ambiguity call has equally applicable candidates with no unique winner.                                                             |
| `K06008` | `call-tower-review`                                          | `near-miss` | The call tower review call selects a unique best candidate.                                                                                               |
| `K06008` | `callable-reference-ambiguity`                               | `fires`     | The callable reference ambiguity call has equally applicable candidates with no unique winner.                                                            |
| `K06008` | `incomparable-callable-reference-receivers`                  | `fires`     | A callable reference names extensions whose receiver types are no subtypes of each other.                                                                 |
| `K06008` | `collection-bound-receiver-ambiguity`                        | `binary`    | Collection bound receiver ambiguity reads a declaration from the class path.                                                                              |
| `K06008` | `collection-bound-receiver-intersect`                        | `near-miss` | The collection bound receiver intersect call selects a unique best candidate.                                                                             |
| `K06008` | `constructor-beside-defaulted-factory`                       | `near-miss` | The constructor beside defaulted factory call selects a unique best candidate.                                                                            |
| `K06008` | `constructor-beside-function-of-its-name`                    | `near-miss` | The constructor beside function of its name call selects a unique best candidate.                                                                         |
| `K06008` | `duplicate-import-paths`                                     | `near-miss` | Repeated imports of the same top-level function, extension, property or classifier name one declaration.                                                  |
| `K06008` | `distinct-source-library-import`                             | `near-miss` | A named import retains independent source and library overloads.                                                                                          |
| `K06008` | `expect-actual-alias-signature`                              | `near-miss` | Alias-equivalent parameter, receiver and return types pair in their declaring compilations.                                                               |
| `K06008` | `expect-actual-typealias-identity`                           | `near-miss` | Expect classifiers implemented by actual typealiases yield one callable signature, preserving distinct overloads.                                         |
| `K06008` | `expect-actual-callable-identity`                            | `near-miss` | A matching expect and actual callable offer one signature to the call.                                                                                    |
| `K06008` | `refining-output-identity`                                   | `near-miss` | A callable in common source and its refining compilation's output enters the call once.                                                                   |
| `K06008` | `refining-output-genuine-ambiguity`                          | `fires`     | Distinct incomparable overloads remain ambiguous alongside a refining compilation's output.                                                               |
| `K06008` | `explicit-generic-callback-tower`                            | `near-miss` | The explicit generic callback tower call selects a unique best candidate.                                                                                 |
| `K06008` | `explicit-java-generic-callback`                             | `near-miss` | The explicit java generic callback call selects a unique best candidate.                                                                                  |
| `K06008` | `function-over-sam`                                          | `near-miss` | The function over sam call selects a unique best candidate.                                                                                               |
| `K06008` | `function-typed-overload-is-more-specific`                   | `near-miss` | The function typed overload is more specific call selects a unique best candidate.                                                                        |
| `K06008` | `generic-companion-call-overloaded-reference`                | `near-miss` | Overloaded callable references in generic callbacks select by their rigid enclosing type parameters.                                                      |
| `K06008` | `function-receiver-signature-overloads`                      | `near-miss` | A parameterized function receiver selects the extension with a compatible signature, including aliases, function bounds and local overloads.              |
| `K06008` | `function-receiver-signature-ambiguity`                      | `fires`     | Both function receiver signatures accept a receiver whose result implements both interfaces.                                                              |
| `K06008` | `overloaded-reference-after-safe-call`                       | `near-miss` | An overloaded standard-library callable reference in a safe-call chain takes its input type from the enclosing generic call.                              |
| `K06008` | `generic-java-sam-list-plus-reference`                       | `binary`    | A class-file `BiFunction` selects `List<String>::plus` in direct returns, overloaded setters, and generic SAM callbacks.                                  |
| `K06008` | `implicit-receiver-extension-order`                          | `near-miss` | The implicit receiver extension order call selects a unique best candidate.                                                                               |
| `K06008` | `java-property-among-accessor-overloads`                     | `near-miss` | The java property among accessor overloads call selects a unique best candidate.                                                                          |
| `K06008` | `java-enum-entries-read-only-compound-assign`                | `near-miss` | `entries` of a Java enum can't be written, so `*=` on it only calls `timesAssign`.                                                                        |
| `K06008` | `library-extension-receiver-overloads`                       | `binary`    | Library extension receiver overloads are reads a declaration from the class path.                                                                         |
| `K06008` | `overload-ambiguity`                                         | `fires`     | The overload ambiguity call has equally applicable candidates with no unique winner.                                                                      |
| `K06008` | `overload-ambiguity-members`                                 | `fires`     | The overload ambiguity members call has equally applicable candidates with no unique winner.                                                              |
| `K06008` | `overload-ambiguity-null-arg`                                | `fires`     | The overload ambiguity null arg call has equally applicable candidates with no unique winner.                                                             |
| `K06008` | `overload-prefers-fewer-omitted-defaults`                    | `near-miss` | The overload prefers fewer omitted defaults call selects a unique best candidate.                                                                         |
| `K06008` | `overload-unique`                                            | `near-miss` | The overload unique call selects a unique best candidate.                                                                                                 |
| `K06008` | `overloads-of-integer-constants`                             | `fires`     | The overloads of integer constants call has equally applicable candidates with no unique winner.                                                          |
| `K06008` | `package-overloads`                                          | `near-miss` | The package overloads call selects a unique best candidate.                                                                                               |
| `K06008` | `package-qualified-overload-ambiguity`                       | `fires`     | The package qualified overload ambiguity call has equally applicable candidates with no unique winner.                                                    |
| `K06008` | `reordered-overloads-are-ambiguous`                          | `fires`     | The reordered overloads are ambiguous call has equally applicable candidates with no unique winner.                                                       |
| `K06008` | `sam-priority-generic-override`                              | `near-miss` | The sam priority generic override call selects a unique best candidate.                                                                                   |
| `K06008` | `sam-priority-review`                                        | `near-miss` | The sam priority review call selects a unique best candidate.                                                                                             |
| `K06008` | `specific-overload-beats-self-bounded-one`                   | `near-miss` | The specific overload beats self bounded one call selects a unique best candidate.                                                                        |
| `K06008` | `string-contains-char`                                       | `near-miss` | The string contains char call selects a unique best candidate.                                                                                            |
| `K06008` | `string-contains-regex`                                      | `near-miss` | The string contains regex call selects a unique best candidate.                                                                                           |
| `K06008` | `string-contains-string`                                     | `near-miss` | The string contains string call selects a unique best candidate.                                                                                          |
| `K06008` | `top-level-overload-chosen-by-argument`                      | `near-miss` | The top level overload chosen by argument call selects a unique best candidate.                                                                           |
| `K06008` | `vararg-and-fixed-generic-overload-arities`                  | `near-miss` | The vararg and fixed generic overload arities call selects a unique best candidate.                                                                       |
| `K06008` | `vararg-overload-genuine-ambiguity`                          | `fires`     | The vararg overload genuine ambiguity call has equally applicable candidates with no unique winner.                                                       |
| `K06008` | `star-imported-type`                                         | `fires`     | Two star imports declare the name that a type or an annotation uses.                                                                                      |
| `K06008` | `star-imported-object`                                       | `fires`     | Two star imports declare the object or class that a value, a qualifier or a `::` reference names.                                                         |
| `K06008` | `star-imported-operand`                                      | `fires`     | An ambiguous object is an operand, a loop range or an assignment's receiver, and reports once.                                                            |
| `K06008` | `star-imported-tested-type`                                  | `fires`     | The type of a tested value does not decide an ambiguous name after `is`.                                                                                  |
| `K06008` | `star-imported-binary`                                       | `binary`    | A library class competes with another library's or the source's own.                                                                                      |
| `K06008` | `star-import-tiers`                                          | `near-miss` | A nearer scope, a renaming import, visibility, the nested class or the only value decides the name.                                                       |
| `K06008` | `low-priority-callback`                                      | `near-miss` | A low-priority function is passed over for a call whose lambda has no written parameter type.                                                             |
| `K06008` | `low-priority-constructor`                                   | `near-miss` | A constructor stands beside a low-priority function of its name.                                                                                          |
| `K06008` | `low-priority-farther-scope`                                 | `near-miss` | A low-priority member stands beside an applicable extension or top-level function.                                                                        |
| `K06008` | `low-priority-implicit-receiver`                             | `near-miss` | A low-priority member of an implicit receiver stands beside an outer scope's function.                                                                    |
| `K06008` | `low-priority-operator`                                      | `near-miss` | An indexed assignment of `null` stands beside a low-priority `set`.                                                                                       |
| `K06008` | `unknown-receiver`                                           | `unknown`   | The receiver cannot resolve; only the underlying missing name or type is reported.                                                                        |
| `K06008` | `recovery-across-calls`                                      | `recovery`  | Ambiguous member, constructor, local, and receiver-extension calls each report once.                                                                      |
| `K06008` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06008` | `incomparable-callable-reference-receivers`                  | `fires`     | callable references whose receiver candidates are incomparable                                                                                            |
| `K06008` | `java-enum-entries-read-only-compound-assign`                | `fires`     | compound assignment to the read-only enum entries property                                                                                                |
| `K06008` | `overridden-generic-transaction-callback`                    | `near-miss` | A generic override is selected through a concrete pool and nested future callbacks.                                                                       |
| `K06008` | `primitive-wrapper-specificity`                              | fires       | A primitive and a flexible wrapper of a different primitive can both apply while neither is more specific.                                                |
| `K06008` | `generic-nested-function-callback`                           | `near-miss` | A generic call accepts a callback whose parameter is a function value and has a unique applicable declaration.                                            |
| `K06008` | `unsolved-callable-target-with-unit-elvis`                   | `near-miss` | An overloaded reference with an open input target in a call discarded by a Unit-context Elvis supplies no resolution ambiguity.                           |
| `K06009` | `bare-companion-value`                                       | `near-miss` | The bare companion value expression resolves to a companion or singleton value.                                                                           |
| `K06009` | `builtin-companion-value`                                    | `binary`    | Builtin companion value reads a declaration from the class path.                                                                                          |
| `K06009` | `class-name-companion-callbacks-and-java-getters`            | `near-miss` | The class name companion callbacks and java getters expression resolves to a companion or singleton value.                                                |
| `K06009` | `class-name-reaches-its-companion-past-instance-members`     | `near-miss` | The class name reaches its companion past instance members expression resolves to a companion or singleton value.                                         |
| `K06009` | `classifier-as-argument`                                     | `fires`     | The classifier as argument expression uses a classifier with no companion object as a value.                                                              |
| `K06009` | `classifier-as-expression-body`                              | `fires`     | The classifier as expression body expression uses a classifier with no companion object as a value.                                                       |
| `K06009` | `classifier-as-local-value`                                  | `fires`     | The classifier as local value expression uses a classifier with no companion object as a value.                                                           |
| `K06009` | `classifier-builtin-as-value`                                | `near-miss` | The classifier builtin as value expression resolves to a companion or singleton value.                                                                    |
| `K06009` | `classifier-unit-as-value`                                   | `near-miss` | The classifier unit as value expression resolves to a companion or singleton value.                                                                       |
| `K06009` | `companion-access`                                           | `near-miss` | The companion access expression resolves to a companion or singleton value.                                                                               |
| `K06009` | `companion-functions-of-a-superclass`                        | `near-miss` | The companion functions of a superclass expression resolves to a companion or singleton value.                                                            |
| `K06009` | `companion-invoke-constructor-lambda-targets`                | `near-miss` | The companion invoke constructor lambda targets expression resolves to a companion or singleton value.                                                    |
| `K06009` | `companion-member-access`                                    | `near-miss` | The companion member access expression resolves to a companion or singleton value.                                                                        |
| `K06009` | `companion-members-in-scope`                                 | `near-miss` | The companion members in scope expression resolves to a companion or singleton value.                                                                     |
| `K06009` | `companion-value-has-companion-type`                         | `near-miss` | The companion value has companion type expression resolves to a companion or singleton value.                                                             |
| `K06009` | `companion-value-is-not-its-class-type-flagged`              | `near-miss` | The companion value is not its class type flagged expression resolves to a companion or singleton value.                                                  |
| `K06009` | `companion-values-and-receivers`                             | `near-miss` | The companion values and receivers expression resolves to a companion or singleton value.                                                                 |
| `K06009` | `no-companion-abstract-class`                                | `fires`     | The no companion abstract class expression uses a classifier with no companion object as a value.                                                         |
| `K06009` | `no-companion-builtin-any`                                   | `binary`    | No companion builtin any reads a declaration from the class path.                                                                                         |
| `K06009` | `no-companion-enum-class`                                    | `fires`     | The no companion enum class expression uses a classifier with no companion object as a value.                                                             |
| `K06009` | `no-companion-interface`                                     | `fires`     | The no companion interface expression uses a classifier with no companion object as a value.                                                              |
| `K06009` | `no-companion-java-class-file`                               | `binary`    | No companion java class file reads a declaration from the class path.                                                                                     |
| `K06009` | `no-companion-java-record`                                   | `fires`     | The no companion java record expression uses a classifier with no companion object as a value.                                                            |
| `K06009` | `kinds-are-values`                                           | `near-miss` | The kinds are values expression resolves to a companion or singleton value.                                                                               |
| `K06009` | `no-companion-same-name-factory-function`                    | `fires`     | The no companion same name factory function expression uses a classifier with no companion object as a value.                                             |
| `K06009` | `no-companion-sibling-recovery`                              | `recovery`  | No companion sibling recovery preserves analysis of the other sites.                                                                                      |
| `K06009` | `no-companion-value-class`                                   | `fires`     | The no companion value class expression uses a classifier with no companion object as a value.                                                            |
| `K06009` | `object-as-value`                                            | `near-miss` | The object as value expression resolves to a companion or singleton value.                                                                                |
| `K06009` | `object-member-access`                                       | `near-miss` | The object member access expression resolves to a companion or singleton value.                                                                           |
| `K06009` | `unknown-name`                                               | `unknown`   | A missing name is unresolved and does not report a missing companion.                                                                                     |
| `K06009` | `nested-type-value`                                          | `fires`     | A nested classifier qualified by its enclosing class is used as a value without a companion.                                                              |
| `K06009` | `nested-class-chain-value`                                   | `fires`     | The final classifier in a nested type chain is used as a value without a companion.                                                                       |
| `K06009` | `nested-companion-value`                                     | `near-miss` | A nested classifier selects its companion value, whose members remain accessible.                                                                         |
| `K06009` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06010` | `function-names-hide-no-package`                             | `near-miss` | Function names hide no package leaves the reference or declaration free of this diagnostic.                                                               |
| `K06010` | `package-as-argument`                                        | `fires`     | The package as argument expression uses a package without a classifier or callable selector.                                                              |
| `K06010` | `package-as-return-value`                                    | `fires`     | The package as return value expression uses a package without a classifier or callable selector.                                                          |
| `K06010` | `package-in-expression-position`                             | `fires`     | The package in expression position expression uses a package without a classifier or callable selector.                                                   |
| `K06010` | `binary-package-qualifier`                                   | `binary`    | A JDK package qualifies a classifier used as a type or value qualifier.                                                                                   |
| `K06010` | `unknown-package-prefix`                                     | `unknown`   | A missing qualifier produces an unresolved-reference error, not a package-as-value error.                                                                 |
| `K06010` | `binary-package-value`                                       | `binary`    | A JDK package used by itself as a value is rejected.                                                                                                      |
| `K06010` | `recovery-after-package`                                     | `recovery`  | A rejected package expression does not prevent subsequent qualified expressions from resolving.                                                           |
| `K06010` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06010` | `alias-only-package`                                         | `fires`     | A package that declares only type aliases is used as a value.                                                                                             |
| `K06011` | `range-to`                                                   | `fires`     | The range to call or access finds an extension whose receiver cannot accept the actual receiver.                                                          |
| `K06011` | `range-until`                                                | `fires`     | The range until call or access finds an extension whose receiver cannot accept the actual receiver.                                                       |
| `K06011` | `receiver`                                                   | `fires`     | The receiver call or access finds an extension whose receiver cannot accept the actual receiver.                                                          |
| `K06011` | `extension-of-another-receiver`                              | `fires`     | A dot call finds an extension whose receiver cannot accept the actual receiver.                                                                           |
| `K06011` | `extension-of-another-receiver-safe-call`                    | `fires`     | A safe call finds an extension whose receiver cannot accept the non-null receiver type.                                                                   |
| `K06011` | `extension-of-another-receiver-infix-call`                   | `fires`     | An infix call finds an extension whose receiver cannot accept the actual receiver.                                                                        |
| `K06011` | `extension-of-another-receiver-index`                        | `fires`     | An index read finds an operator extension whose receiver cannot accept the actual receiver.                                                               |
| `K06011` | `object-own-method-beside-inherited-extension`               | `fires`     | The object own method beside inherited extension call or access finds an extension whose receiver cannot accept the actual receiver.                      |
| `K06011` | `actual-of-another-receiver`                                 | `fires`     | The actual of another receiver call or access finds an extension whose receiver cannot accept the actual receiver.                                        |
| `K06011` | `extension-on-instance-of-builtin`                           | `fires`     | The extension on instance of builtin call or access finds an extension whose receiver cannot accept the actual receiver.                                  |
| `K06011` | `explicit-this-outside-type-check`                           | `fires`     | The explicit this outside type check call or access finds an extension whose receiver cannot accept the actual receiver.                                  |
| `K06011` | `bare-call-receiver`                                         | `fires`     | The bare call receiver call or access finds an extension whose receiver cannot accept the actual receiver.                                                |
| `K06011` | `bounded-receiver-java-interop`                              | `near-miss` | The bounded receiver java interop access selects an extension or member applicable to the receiver.                                                       |
| `K06011` | `dependent-captured-enum-extension`                          | `near-miss` | A star-projected recursively bounded receiver retains a proper dependent result through generic extension selection.                                      |
| `K06011` | `class-file-property-jvm-getter-does-not-hide-extension`     | `near-miss` | The class file property jvm getter does not hide extension access selects an extension or member applicable to the receiver.                              |
| `K06011` | `common-extension-used-from-refining-source-set`             | `near-miss` | The common extension used from refining source set access selects an extension or member applicable to the receiver.                                      |
| `K06011` | `explicit-import-extension-falls-back-to-default-import`     | `near-miss` | The explicit import extension falls back to default import access selects an extension or member applicable to the receiver.                              |
| `K06011` | `extension-of-another-file-in-the-package`                   | `near-miss` | The extension of another file in the package access selects an extension or member applicable to the receiver.                                            |
| `K06011` | `extension-on-platform-receiver`                             | `near-miss` | The extension on platform receiver access selects an extension or member applicable to the receiver.                                                      |
| `K06011` | `extension-over-private-function-of-another-file`            | `near-miss` | The extension over private function of another file access selects an extension or member applicable to the receiver.                                     |
| `K06011` | `extension-property-access`                                  | `near-miss` | The extension property access access selects an extension or member applicable to the receiver.                                                           |
| `K06011` | `extension-property-dispatch-tower`                          | `near-miss` | The extension property dispatch tower access selects an extension or member applicable to the receiver.                                                   |
| `K06011` | `extension-property-does-not-answer-nullable-call`           | `near-miss` | The extension property does not answer nullable call access selects an extension or member applicable to the receiver.                                    |
| `K06011` | `extension-property-losing-inferred-type`                    | `near-miss` | The extension property losing inferred type access selects an extension or member applicable to the receiver.                                             |
| `K06011` | `extension-property-most-specific-receiver`                  | `near-miss` | The extension property most specific receiver access selects an extension or member applicable to the receiver.                                           |
| `K06011` | `extension-property-on-other-platform-receiver`              | `fires`     | The extension property on other platform receiver call or access finds an extension whose receiver cannot accept the actual receiver.                     |
| `K06011` | `extension-property-on-platform-receiver`                    | `near-miss` | The extension property on platform receiver access selects an extension or member applicable to the receiver.                                             |
| `K06011` | `extensions-of-other-receivers-fire-none-applicable`         | `near-miss` | The extensions of other receivers fire none applicable access selects an extension or member applicable to the receiver.                                  |
| `K06011` | `implicit-dispatch-extension-property-call`                  | `near-miss` | The implicit dispatch extension property call access selects an extension or member applicable to the receiver.                                           |
| `K06011` | `invariant-inner-extension-call-chain`                       | `near-miss` | The invariant inner extension call chain access selects an extension or member applicable to the receiver.                                                |
| `K06011` | `invariant-inner-extension-receivers`                        | `fires`     | The invariant inner extension receivers call or access finds an extension whose receiver cannot accept the actual receiver.                               |
| `K06011` | `library-extension-array-bound-receiver`                     | `near-miss` | The library extension array bound receiver access selects an extension or member applicable to the receiver.                                              |
| `K06011` | `library-extension-array-sort`                               | `binary`    | Library extension array sort reads a declaration from the class path.                                                                                     |
| `K06011` | `library-extension-double-extrema`                           | `binary`    | Library extension double extrema reads a declaration from the class path.                                                                                 |
| `K06011` | `library-extension-int-extrema`                              | `binary`    | Library extension int extrema reads a declaration from the class path.                                                                                    |
| `K06011` | `library-extension-other-extrema`                            | `binary`    | Library extension other extrema reads a declaration from the class path.                                                                                  |
| `K06011` | `library-extension-regex-split`                              | `binary`    | Library extension regex split reads a declaration from the class path.                                                                                    |
| `K06011` | `local-extension-functions-take-their-receiver`              | `near-miss` | The local extension functions take their receiver access selects an extension or member applicable to the receiver.                                       |
| `K06011` | `matching-receiver-extension`                                | `near-miss` | The matching receiver extension access selects an extension or member applicable to the receiver.                                                         |
| `K06011` | `package-extension-that-does-not-fit-leaves-default-import`  | `near-miss` | The package extension that does not fit leaves default import access selects an extension or member applicable to the receiver.                           |
| `K06011` | `read-of-unfit-extension-function`                           | `fires`     | The read of unfit extension function call or access finds an extension whose receiver cannot accept the actual receiver.                                  |
| `K06011` | `receiver-type-argument`                                     | `fires`     | A generic extension receiver requires a different invariant type argument from the actual receiver.                                                       |
| `K06011` | `receiver-meets-type-parameter-bounds`                       | `fires`     | The receiver meets type parameter bounds call or access finds an extension whose receiver cannot accept the actual receiver.                              |
| `K06011` | `subtype-receiver-extension`                                 | `near-miss` | The subtype receiver extension access selects an extension or member applicable to the receiver.                                                          |
| `K06011` | `generic-receiver-extension-chains`                          | `near-miss` | A generic extension on a collection of bounded values or on a covariant result alias accepts its inferred receiver.                                       |
| `K06011` | `wrong-receiver-extension`                                   | `fires`     | The wrong receiver extension call or access finds an extension whose receiver cannot accept the actual receiver.                                          |
| `K06011` | `wrong-receiver-extension-unrelated`                         | `fires`     | The wrong receiver extension unrelated call or access finds an extension whose receiver cannot accept the actual receiver.                                |
| `K06011` | `bound-names-type-parameter`                                 | `near-miss` | An extension whose receiver's bound names another type parameter applies to a star-projected value.                                                       |
| `K06011` | `unknown-receiver`                                           | `unknown`   | The receiver cannot resolve; only the underlying missing name or type is reported.                                                                        |
| `K06011` | `recovery-across-receiver-scopes`                            | `recovery`  | The wrong receiver reports at each call and inference continues into the next function.                                                                   |
| `K06011` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06011` | `binary-java-receiver-private-member-extension`              | binary      | On the real binary Java receiver, a private member extension applies only to its declared receiver type.                                                  |
| `K06011` | `wrong-receiver-candidate-result`                            | `recovery`  | An inapplicable receiver candidate retains its substituted return type for enclosing inference.                                                           |
| `K06012` | `callable-ref-to-annotation`                                 | `fires`     | The callable ref to annotation reference points to an annotation constructor.                                                                             |
| `K06012` | `callable-ref-to-annotation-arg`                             | `fires`     | The callable ref to annotation arg reference points to an annotation constructor.                                                                         |
| `K06012` | `callable-ref-to-annotation-return`                          | `fires`     | The callable ref to annotation return reference points to an annotation constructor.                                                                      |
| `K06012` | `callable-ref-to-class`                                      | `near-miss` | Callable ref to class leaves the reference or declaration free of this diagnostic.                                                                        |
| `K06012` | `binary-constructor`                                         | `binary`    | A callable reference to a class from the JDK resolves to its constructor.                                                                                 |
| `K06012` | `recovery-after-reference`                                   | `recovery`  | An annotation constructor reference reports once and a later normal constructor reference resolves.                                                       |
| `K06012` | `binary-annotation`                                          | `binary`    | A standard-library annotation classifier is referenced as a constructor.                                                                                  |
| `K06012` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06012` | `unknown-constructor`                                        | `unknown`   | A missing callable name is not an annotation declaration.                                                                                                 |
| `K06014` | `missing-binary-superclass`                                  | `fires`     | A subclass inherits a class whose immediate superclass is missing.                                                                                        |
| `K06014` | `unused-import-clean`                                        | `near-miss` | An unused import of the incomplete class is valid.                                                                                                        |
| `K06014` | -                                                            | `unknown`   | An unresolved direct supertype has no class-file dependency to inspect; name resolution reports it.                                                       |
| `K06014` | -                                                            | `gate`      | The dependency check has no language-level gate.                                                                                                          |
| `K06014` | `missing-binary-superclass`                                  | `binary`    | The direct superclass comes from a class file.                                                                                                            |
| `K06014` | -                                                            | `recovery`  | The check reports after direct-supertype resolution and leaves the resolved supertype in place.                                                           |
| `K06015` | `script-iterator`                                            | `fires`     | The script iterator convention has multiple applicable candidates.                                                                                        |
| `K06015` | `script-hasnext`                                             | `fires`     | The script hasnext convention has multiple applicable candidates.                                                                                         |
| `K06015` | `component-n`                                                | `fires`     | Two applicable component functions conflict for one destructuring position.                                                                               |
| `K06015` | `get-value`                                                  | `fires`     | Two applicable getValue conventions from separate receiver bounds conflict.                                                                               |
| `K06015` | `has-next`                                                   | `fires`     | Two applicable hasNext conventions conflict on the iterator return type.                                                                                  |
| `K06015` | `iterator`                                                   | `fires`     | Two applicable iterator conventions conflict.                                                                                                             |
| `K06015` | `provide-delegate`                                           | `near-miss` | The provide delegate convention selects one applicable candidate.                                                                                         |
| `K06015` | `set-value`                                                  | `fires`     | Two applicable setValue conventions from separate receiver bounds conflict.                                                                               |
| `K06015` | `convention-call-destructuring-pair`                         | `binary`    | Convention call destructuring pair reads a declaration from the class path.                                                                               |
| `K06015` | `convention-call-for-loop-over-list`                         | `binary`    | Convention call for loop over list reads a declaration from the class path.                                                                               |
| `K06015` | `convention-call-for-loop-over-range`                        | `binary`    | Convention call for loop over range reads a declaration from the class path.                                                                              |
| `K06015` | `convention-call-inherited-twice`                            | `near-miss` | The convention call inherited twice convention selects one applicable candidate.                                                                          |
| `K06015` | `convention-call-unique-arity`                               | `near-miss` | The convention call unique arity convention selects one applicable candidate.                                                                             |
| `K06015` | `unknown-receiver`                                           | `unknown`   | A resolved iterator has an unresolved return type, so no ambiguity is inferred for its next or hasNext members.                                           |
| `K06015` | `recovery-after-iterator`                                    | `recovery`  | An ambiguous iterator reports once and a subsequent ordinary loop resolves.                                                                               |
| `K06015` | `next`                                                       | `fires`     | Two applicable next conventions compete after iterator and hasNext resolve.                                                                               |
| `K06015` | -                                                            | `gate`      | The rule has no language-level or feature check.                                                                                                          |
| `K06016` | `class-member`                                               | `fires`     | An ordinary member and an enum shorthand entry compete.                                                                                                   |
| `K06016` | `context-sensitive-resolution-ambiguity`                     | `near-miss` | The context sensitive resolution ambiguity arm resolves without competing distinct values.                                                                |
| `K06016` | `local-val`                                                  | `fires`     | A local value and an enum shorthand entry compete.                                                                                                        |
| `K06016` | `parameter`                                                  | `fires`     | A parameter and an enum shorthand entry compete.                                                                                                          |
| `K06016` | `qualified`                                                  | `near-miss` | The qualified arm resolves without competing distinct values.                                                                                             |
| `K06016` | `sealed-class-leaf`                                          | `near-miss` | The sealed class leaf arm resolves without competing distinct values.                                                                                     |
| `K06016` | `sealed-object`                                              | `near-miss` | The sealed object arm resolves without competing distinct values.                                                                                         |
| `K06016` | `sealed-object-member`                                       | `fires`     | The sealed object member arm has competing shorthand and value candidates or multiple matching sealed leaves.                                             |
| `K06016` | `sealed-qualified`                                           | `near-miss` | The sealed qualified arm resolves without competing distinct values.                                                                                      |
| `K06016` | `enum-companion-extension-when-ambiguity`                    | `fires`     | The enum companion extension when ambiguity arm has competing shorthand and value candidates or multiple matching sealed leaves.                          |
| `K06016` | `enum-companion-extension-when`                              | `near-miss` | The enum companion extension when arm resolves without competing distinct values.                                                                         |
| `K06016` | `sealed-when-binary-transitive-leaf`                         | `binary`    | Sealed when binary transitive leaf reads a declaration from the class path.                                                                               |
| `K06016` | `binary-imported-leaf-identity`                              | `binary`    | A leaf imported from class files and the same leaf found through sealed metadata represent one candidate.                                                 |
| `K06016` | `sealed-when-callable-names`                                 | `near-miss` | The sealed when callable names arm resolves without competing distinct values.                                                                            |
| `K06016` | `sealed-when-imported-same-leaf`                             | `near-miss` | The sealed when imported same leaf arm resolves without competing distinct values.                                                                        |
| `K06016` | `sealed-when-top-level-value-ambiguity`                      | `fires`     | The sealed when top level value ambiguity arm has competing shorthand and value candidates or multiple matching sealed leaves.                            |
| `K06016` | `sealed-when-transitive-ambiguity`                           | `fires`     | The sealed when transitive ambiguity arm has competing shorthand and value candidates or multiple matching sealed leaves.                                 |
| `K06016` | `unknown-subject`                                            | `unknown`   | The subject cannot resolve; only the underlying missing name or type is reported.                                                                         |
| `K06016` | `recovery-after-arm`                                         | `recovery`  | An ambiguous shorthand arm reports once and a qualified later arm resolves.                                                                               |
| `K06016` | `feature-disabled`                                           | `gate`      | Without opt-in, an unqualified enum entry with no ordinary binding is unresolved.                                                                         |
| `K06016` | `feature-enabled`                                            | `gate`      | With opt-in, the same unqualified enum entry resolves against the subject.                                                                                |
| `K06016` | `compatible-ordinary-value`                                  | `near-miss` | An ordinary value of the subject enum type wins over contextual shorthand.                                                                                |
| `K06016` | `nullable-ordinary-value`                                    | `fires`     | A nullable ordinary value cannot satisfy a non-null subject type and competes with the shorthand enum entry.                                              |
| `K06017` | `class-method`                                               | `fires`     | Two context parameters match a member call requirement.                                                                                                   |
| `K06017` | `anonymous-context-parameter`                                | `near-miss` | One anonymous context parameter supplies the required context type without ambiguity.                                                                     |
| `K06017` | `no-context`                                                 | `near-miss` | The no context call has at most one matching context parameter.                                                                                           |
| `K06017` | `single-match`                                               | `near-miss` | The single match call has at most one matching context parameter.                                                                                         |
| `K06017` | `two-params`                                                 | `fires`     | Two context parameters match the same required context type.                                                                                              |
| `K06017` | `call-tower-review-context`                                  | `fires`     | More than one context parameter matches the call tower review context call requirement.                                                                   |
| `K06017` | `binary-context-type`                                        | `binary`    | A single context parameter of a JDK type satisfies a context requirement.                                                                                 |
| `K06017` | `recovery-after-context-call`                                | `recovery`  | An ambiguous context call reports once and the following ordinary call resolves.                                                                          |
| `K06017` | -                                                            | `gate`      | The context-parameter syntax has its own language-feature check; the ambiguity count has no language-level guard.                                         |
| `K06017` | `unknown-context-type`                                       | `unknown`   | An unresolved context requirement cannot establish two matching context arguments.                                                                        |

## Failure paths

- `K06001`, `K06004`: the node types as `TypeKind::Error` (absorbing),
  and `K06004` records considered candidates for a did-you-mean
  `quickfix` code action.
- `K06002`: the jump recovers as a plain `return`.
- `K06003`: resolves to the enum type.
- `K06009`: types the name as `TypeKind::Error` and keeps the type-name
  binding for navigation. A classifier with a companion object types as
  the companion's type (`Holder.Fac`, `String.Companion`,
  `UInt.Companion`), or as the classifier itself when the companion's
  type cannot be named.
- `K06006`: resolves to the nested class.
- `K06007`: types the call as `TypeKind::Error` and keeps the value
  binding.
- `K06010`, `K06012`: bind to an error value or reference.
- `K06011`: binds the wrong-receiver candidate.
- `K06008`, `K06017`: bind the first candidate and list all.
- `K06015`: binds no candidate and recovers like the missing case
  (declared type or error type for `getValue`, unchanged receiver for
  `provideDelegate`, diagnostic only for `setValue`).
- `K06016`: leaves an ordinary-scope resolution in place when one
  exists; multiple matching sealed leaves without an ordinary value type
  as error.
- `K06013`: the import binds to the classpath type so uses resolve.
- `K06014`: the subclass retains its resolved direct supertype and the
  missing dependency types as `TypeKind::Error`.
