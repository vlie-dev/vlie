---
id: SPC-1570
artifact: spec
status: live
revised: 2026-12-29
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
- **16 emitted:** `K06001`–`K06004`, `K06006`–`K06017` (364 fixtures in
  `tests/diagnostics/kotlin/06-resolution/`: 166 firing `K06*` across 14
  codes, 176 clean negatives and 22 firing only codes of other themes;
  `K06013` and `K06014` are verified by byte-level unit tests over
  temporary JARs).
- **1 registered without an emission site:**
  `K06005 ResolutionToClassifier` (`REQ-5855`). A bare classifier in
  value position reports `K06009`; `K06005` stays registered for
  `kotlinc`'s call-resolution `RESOLUTION_TO_CLASSIFIER`, which no rule
  emits.
- **Emitting crates:**
- `vlie-infer` (`walk/call.rs`, `walk/resolve.rs`,
  `walk/kotlin_call/diagnostics.rs`, `walk/callable_ref.rs`,
  `walk/setter_access.rs`, `walk/func.rs`, `walk/delegate.rs`,
  `walk/convention.rs`, `walk/flow.rs`): `K06004`, `K06006`–`K06009`,
  `K06011`, `K06012`, `K06015`–`K06017`.
- `vlie-analysis` (`semantic/kotlin/resolution.rs`,
  `semantic/kotlin/resolution_labels.rs`): `K06001`–`K06003`, `K06010`.
- `vlie-resolve` (`import_map.rs`): `K06013`, `K06014`.
- `vlie-service` (`fixes.rs`) attaches the `AddImport` quick fix to
  `K06001` and `K06004` and emits no diagnostics.

## Scope

Theme `06` covers Kotlin names that fail to bind: unresolved references,
types, members, and labels; references to the wrong kind of entity;
ambiguity between equally applicable candidates; and corrupt or
incomplete classpath dependencies. It defines 17 descriptors (`K06001`
through `K06017`), of which 16 are emitted and 1 (`K06005`) is
registered in `kind.rs` without an emission site.

## Boundary

- **Stage split**: Use-site checks that depend on receiver or expression
  types run as model by-products of the `inference` walk (`vlie-infer`)
  so semantic checks never rebuild walk state; import-level classpath
  checks (`K06013`, `K06014`) run in `file_import_map` (`vlie-resolve`);
  model-only checks (`K06001`, `K06002`, `K06003`, `K06010`) run in
  semantic analysis (`vlie-analysis`).
- **Code split rationale**: Known binding-failure causes split out of
  `K06004` because each cause drives a distinct diagnostic hint and
  quick fix (for example, qualifying `Outer.Nested` versus correcting a
  misspelling). Likewise, Vlie splits `kotlinc`'s single
  `UNRESOLVED_REFERENCE` factory across syntactic categories rather than
  reporting one code: unlike Java (which splits use sites into `J06001`,
  `J06004`, `J06005`, and `J06006`), Kotlin places the split boundary
  between type position (`K06001`, semantic analysis) and use site
  (`K06004`, inference walk), unifying callee, bare name, qualifier
  segment, and property/field under `K06004` while keeping extension and
  annotation categories out of this pass. This split drives distinct
  messages and per-code quick-fix candidates: `vlie-service` `AddImport`
  offers types and typealiases only for `K06001`, and also offers
  top-level functions, properties, and receiver-compatible extensions
  for `K06004` (`SPC-0370`). If extension or annotation resolution needs
  no separate code, those categories stay in `K06004`.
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
`Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor                             | Level | Counterpart                                                                                                                                             | Stage             | Status                 |
| -------- | -------------------------------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | ---------------------- |
| `K06001` | `KUnresolvedTypeRef`                   | Error | `kotlinc["UNRESOLVED_REFERENCE"]`                                                                                                                       | Semantic analysis | Emitted                |
| `K06002` | `KUnresolvedLabel`                     | Error | `kotlinc["UNRESOLVED_LABEL"]`                                                                                                                           | Semantic analysis | Emitted                |
| `K06003` | `KEnumEntryAsType`                     | Error | `kotlinc["ENUM_ENTRY_AS_TYPE"]`                                                                                                                         | Semantic analysis | Emitted                |
| `K06004` | `KUnresolvedReference`                 | Error | `kotlinc["UNRESOLVED_REFERENCE", "HAS_NEXT_MISSING", "NEXT_MISSING", "DSL_SCOPE_VIOLATION", "NO_GET_METHOD", "NO_SET_METHOD"]`                          | Inference         | Emitted                |
| `K06005` | `KResolutionToClassifier`              | Error | `kotlinc["RESOLUTION_TO_CLASSIFIER"]`                                                                                                                   | —                 | Registered (unemitted) |
| `K06006` | `KNestedClassViaInstance`              | Error | `kotlinc["NESTED_CLASS_ACCESSED_VIA_INSTANCE_REFERENCE"]`                                                                                               | Inference         | Emitted                |
| `K06007` | `KFunctionExpected`                    | Error | `kotlinc["FUNCTION_EXPECTED"]`                                                                                                                          | Inference         | Emitted                |
| `K06008` | `KOverloadResolutionAmbiguity`         | Error | `kotlinc["OVERLOAD_RESOLUTION_AMBIGUITY", "ASSIGN_OPERATOR_AMBIGUITY"]`                                                                                 | Inference         | Emitted                |
| `K06009` | `KNoCompanionObject`                   | Error | `kotlinc["NO_COMPANION_OBJECT"]`                                                                                                                        | Inference         | Emitted                |
| `K06010` | `KExpressionExpectedPackageFound`      | Error | `kotlinc["EXPRESSION_EXPECTED_PACKAGE_FOUND"]`                                                                                                          | Semantic analysis | Emitted                |
| `K06011` | `KUnresolvedReferenceWrongReceiver`    | Error | `kotlinc["UNRESOLVED_REFERENCE_WRONG_RECEIVER"]`                                                                                                        | Inference         | Emitted                |
| `K06012` | `KCallableReferenceLhsNotAClass`       | Error | `kotlinc["CALLABLE_REFERENCE_LHS_NOT_A_CLASS", "CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR"]`                                                         | Inference         | Emitted                |
| `K06013` | `KDeserializationError`                | Error | `kotlinc["DESERIALIZATION_ERROR"]`                                                                                                                      | Import map        | Emitted                |
| `K06014` | `KMissingDependencyClass`              | Error | `kotlinc["MISSING_DEPENDENCY_CLASS", "MISSING_DEPENDENCY_SUPERCLASS"]`                                                                                  | Import map        | Emitted                |
| `K06015` | `KConventionCallAmbiguity`             | Error | `kotlinc["DELEGATE_SPECIAL_FUNCTION_AMBIGUITY", "ITERATOR_AMBIGUITY", "HAS_NEXT_FUNCTION_AMBIGUITY", "NEXT_AMBIGUITY", "COMPONENT_FUNCTION_AMBIGUITY"]` | Inference         | Emitted                |
| `K06016` | `KContextSensitiveResolutionAmbiguity` | Error | `kotlinc["CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY"]`                                                                                                     | Inference         | Emitted                |
| `K06017` | `KAmbiguousContextArgument`            | Error | `kotlinc["AMBIGUOUS_CONTEXT_ARGUMENT"]`                                                                                                                 | Inference         | Emitted                |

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
  (value, catch, and constructor parameter, return and receiver type,
  property type, `typealias` expansion, supertype including anonymous
  `object : T`, type-parameter bound, and the operand of `as`, `as?`,
  `is`, and `when` `is` conditions) with
  `SemanticContext::resolve_type_ref_at`, recursing into type arguments.
  It fires only for a named `KT_USER_TYPE` head (with nullable,
  function, parenthesized, and definitely-non-null wrappers unwrapped)
  with a non-empty name that is not an in-scope type parameter, not a
  same-file type or `typealias`, not a class that a body around it
  declares or that a class declared in one inherits, not the bare name
  of a `typealias` a block around it declares before it, and for which
  resolution returns `None`. A `typealias` gives no access to the
  classes nested in the type it names, so `Alias.Nested` is reported at
  its last name. (REQ-5851)
- Message:
  `"Unresolved reference '{0}' in type position. Import the type, add the dependency, or correct the name."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/resolution.rs`); FIR
  `UNRESOLVED_REFERENCE` (type position).

### K06002 UnresolvedLabel

- Trigger: `KotlinUnresolvedLabelCheck` asks `return_target`
  (`crates/vlie-parser/src/ast/kotlin/labels.rs`) for the target of each
  `return@x` and reports `ReturnTarget::Unresolved`. The walk outward
  from the `return` checks each explicit `x@`, the implicit label of
  each function literal and anonymous function, which is the name of the
  function it is an argument of, and the name of each declared function.
  An explicit label hides the implicit one. A property accessor, a
  constructor and an initializer block have no label. (REQ-5852)
- Message:
  `"Unresolved label '@{0}'. No enclosing loop or function carries this label. Add a matching label, or use an in-scope one."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/resolution_labels.rs`); FIR
  `UNRESOLVED_LABEL`.

### K06003 EnumEntryAsType

- Trigger: a qualified type head such as `Color.RED` binds nothing, its
  prefix resolves via `resolve_type_ref_to_id` to an `enum` declaration,
  and the final segment matches one of its enum constants; the check
  owns the node and suppresses `K06001`. (REQ-5853)
- Message:
  `"Use of an enum entry name as a type is prohibited. Use the enum type '{0}' instead."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/resolution.rs`); FIR
  `ENUM_ENTRY_AS_TYPE`.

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
  callee is missing, as kotlinc reports the receiver alone. A `for`
  loop's synthetic `hasNext()` and `next()` (`SPC-0610`) each report
  when the iterator's type lacks them. A Java generic call with explicit
  type arguments supplies the substituted result type of the applicable
  method to the following member and extension lookups (`SPC-0550`).
  Nullable extension receivers remain available after this substitution;
  a missing extension on a known receiver still reports `K06004`. A
  Kotlin library callback supplies its declared, substituted lambda
  receiver to the scope tower, including suspend and nested receiver
  lambdas (`SPC-0560`). Members and applicable extensions reached
  through those receiver scopes resolve without this diagnostic.
  (REQ-7341, REQ-9716)
- An extension-function-type callback from Kotlin source or binary
  metadata binds its receiver before member resolution, including when
  the callee is package-qualified or the receiver is a Java class.
  Explicit `this`, labeled `this` and bare calls can select the
  receiver's instance members. For example, `timer`, `fixedRateTimer`
  and `timerTask` callbacks resolve `TimerTask.cancel()` even inside
  another class (`SPC-0550`, `SPC-0560`, REQ-9716).
- API-version availability: Kotlin callable declarations (library and
  source functions, properties, property getters and setters,
  constructors, source enum entries, and typealiases in constructor-call
  or callable-reference position, including the expanded class's own
  bound) annotated with `@SinceKotlin("V")` (including three-part
  `major.minor.patch` bounds, without `@WasExperimental`) or carrying a
  hidden `API_VERSION` requirement newer than the compilation's
  effective Kotlin API version (`vlie_salsa::kotlin_api_version`,
  defaulting to the language version when `-api-version` is omitted) are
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
- Bare name (`infer_path`): a dotted qualifier's first segment that is
  neither a package nor a type, or a standalone name with no candidate
  after the resolution guards. A bare `when` condition also resolves
  against the subject's sealed hierarchy as described under `K06016`.
- Property or field (`infer_field_access`): `recv.member` is absent from
  the effective receiver type and its resolved supertypes, including
  each component of a smart-cast intersection (`SPC-0560`), after
  enum-entry selection and in-scope extension suppression, with declared
  owners and fully resolved supertype chains. For an intersection, every
  component must have known members before absence is reported. Kotlin
  instance receivers (explicit receivers, `this`, and implicit extension
  or lambda receivers) exclude static Java fields and Kotlin class-level
  static properties before selecting candidates. Object and companion
  properties remain instance members even with static JVM backing
  fields. A static-only value reached through an instance reports
  `K06004` when no synthetic property or extension matches. Static type
  qualifiers select static values, and bare names inside a Kotlin
  subclass of a Java class still reach inherited static fields.
  (REQ-5854, REQ-9716)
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
  extensions it takes. An instance member neither answers nor hides a
  companion member. The companion is a receiver as any value is, with
  its Java getters and with a property it hides yielding to another, and
  a lambda argument takes its parameters from the same static scope and
  then the companion. When nothing takes the name and the class and its
  companion are fully known, the access reports an unresolved reference,
  matching kotlinc 2.x. The serialization-generated companion member
  `serializer` participates in the same member lookup as source-written
  companion methods, including beside imported functions of that name
  (REQ-9716). Beside a companion, a call of a static entry or property
  that can't be invoked reports `K06007`, and a static function keeps
  its argument diagnostics. An `object`'s name is its instance.
  (REQ-9948)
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
  an enclosing `context(...)` parameter, `it` in a lambda without a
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
- A call on a receiver of unknown type takes only an extension as its
  candidate, and reports nothing about how its arguments fit it. A
  function or class member that declares no receiver doesn't answer it,
  so the call reports nothing and its type is unknown. (REQ-5854,
  REQ-6102)
- A bare, receiver-less constructor call such as `Plain()` inside a
  function body resolves as a constructor call when the class is
  declared in the same file, another file, or an enclosing lexical
  block. A local class is visible from its declaration through the rest
  of its block, including nested blocks, and its applicable constructors
  take part in call selection without reporting `K06004`. (REQ-8512)
- Message:
  `"Unresolved reference '{0}'. No callable, member, or name with this identifier is visible here. Check the spelling, add an import, or define it."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`,
  `crates/vlie-infer/src/walk/resolve.rs`,
  `crates/vlie-infer/src/walk/dsl_scope.rs`); FIR `UNRESOLVED_REFERENCE`
  at an explicit use, `DSL_SCOPE_VIOLATION` at a hidden receiver's
  member, `HAS_NEXT_MISSING` and `NEXT_MISSING` at a `for` loop’s
  iterable for the corresponding implicit calls. One code unifies Java's
  name, method, and qualifier-segment split.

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
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`,
  `crates/vlie-infer/src/walk/resolve.rs`); FIR
  `NESTED_CLASS_ACCESSED_VIA_INSTANCE_REFERENCE`.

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
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `FUNCTION_EXPECTED`.

### K06008 OverloadResolutionAmbiguity

- Trigger: `kotlin_overload_ambiguity` reads the applicable candidates
  from the selected Kotlin scope level, including imported library
  overloads, package-qualified calls, constructors, written receiver
  calls, and ordinary calls through a lambda receiver. Synthesized
  convention calls use `K06015`. At least two signatures apply and there
  is no unique most specific signature. The applicable pool excludes
  lower-priority Kotlin declarations requiring Java SAM conversion when
  an ordinary candidate applies at the same level (SPC-0550).
  Specificity compares the function types of converted SAM parameters.
  If no unique winner emerges, selection tries non-generic declarations
  and then the SAM conversion preference and declared parameter types
  (SPC-0550). Between mutually specific signatures, non-generic
  declarations take precedence over generic declarations, followed by
  fixed arity over variable arity and fewer omitted defaults. Distinct
  source overloads whose argument mapping yields the same formal types
  still compete. Extension candidates on a type-parameter, intersection,
  captured, aliased, or flexible receiver are filtered against all
  reachable upper-bound classes (`walk/receiver_bounds.rs`, `SPC-0550`):
  declared extensions check both receiver class membership and receiver
  type arguments (`walk/call.rs::takes_receiver`), while
  extension-function values and local extensions apply a class-only
  prefilter (`walk/extension.rs::receiver_accepts`), so extensions whose
  receivers do not match the bound (such as array overloads on a
  collection-bounded receiver) do not compete while genuinely ambiguous
  extensions that accept the bound report `K06008`. Mapped library
  extensions with the same formal types and specificity rank are grouped
  when each is at least as specific as the other (SPC-0550). Extension
  overloads that agree on a lambda's input types use those types to
  infer its result for applicability, including the numeric result
  overloads of `sumOf` (SPC-0550). An unresolved argument, receiver,
  reachable receiver upper bound, or applicable signature's effective
  parameter or receiver cannot establish ambiguity (REQ-5858). Nor can a
  candidate with a type parameter bounded by another of its own
  (`fun <T, S : T?> f(a: T, b: S)`), which kotlinc rejects when the two
  are given types with no common value. A common source set's function
  is one candidate in every source set that refines it, because
  `source_package_members` gives it once, under its declaring file
  (`SPC-0600`). A bytecode `@file:JvmMultifileClass` declaration is also
  one candidate, read from its declaring multi-file part (`k = 5`) while
  skipping the multi-file facade dispatcher (`k = 4`) (`SPC-0720`).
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
- Message:
  `"Overload resolution ambiguity between candidates for '{0}'. Add an explicit type or cast to select one overload."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs` and
  `crates/vlie-infer/src/walk/callable_ref.rs`); FIR
  `OVERLOAD_RESOLUTION_AMBIGUITY`.

### K06009 NoCompanionObject

- Trigger: value-namespace resolution of a bare path misses, the name
  resolves to a type (`ResolvedName::Type`) in bare value position of a
  Kotlin or KotlinScript file (not a dot receiver, call callee, or
  callable-reference left-hand side), and `classify_classifier_value`
  finds a class, interface, fun interface, enum class, or annotation
  class that is proven to declare no companion object. The declaration
  answers through `DeclProvider::companion_fact`: a source type from its
  item tree, a bytecode type from Kotlin metadata, a builtin from its
  table (`Byte`, `Short`, `Int`, `Long`, `Float`, `Double`, `Char`,
  `Boolean`, `String`, and `Enum` have a `Companion`). A readable class
  file with no `@Metadata` is a Java class and reports
  `CompanionFact::Absent`, so a Java library class, a Java source class,
  and a Java record are flagged; a class file javac cannot read, Kotlin
  metadata that failed to decode, and an unresolved or synthetic type
  report `CompanionFact::Unknown` and are not flagged. The declaration
  is the one the reader sees: a platform compilation reads the companion
  object of the `actual` class, and the common one that of the `expect`
  class (REQ-2547). A class, interface, fun interface, enum class,
  annotation class, value class, or record is classified; a type alias
  is not. A classifier name wins over a same-named function (a source or
  library factory such as `fun Shape(n: Int)` or `List(...)`), because a
  bare Kotlin name is never a function value. A name wrapped in
  parentheses is classified like the bare name. An `object`, a
  `companion object`, and `kotlin.Unit` are values. Member access, a
  call, and a callable reference through the name are not value uses;
  `Foo.bar` without a companion reports `K06004` (REQ-9948). (REQ-9947,
  REQ-5855)
- Message:
  `"Classifier '{0}' does not have a companion object, so it cannot be used as an expression. Add a 'companion object', or use an instance."`
- Emission: inference (`crates/vlie-infer/src/walk/resolve.rs`); FIR
  `NO_COMPANION_OBJECT`.

### K06010 ExpressionExpectedPackageFound

- Trigger: `KotlinExpressionExpectedPackageCheck` finds an outermost
  `KT_DOT_EXPR` in value position (not a receiver of a further access,
  not a call callee, and not under an import or package directive) whose
  whole path is a real package (`package_exists`) and does not resolve
  to a type. (REQ-5860)
- Message:
  `"Expression expected, but a package name was found. Append a member, e.g. '{0}.Date'."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/resolution.rs`); FIR
  `EXPRESSION_EXPECTED_PACKAGE_FOUND`.

### K06011 UnresolvedReferenceWrongReceiver

- Trigger: a property access `receiver.name` resolves to no class
  member, same-file extensions named `name` exist, every one of their
  receivers resolves, and `classify_extension_receiver` finds the actual
  receiver a subtype of none. If any extension receiver cannot be
  resolved, the access counts as resolved. A call written through a
  receiver, `receiver.name(...)`, `receiver?.name(...)`,
  `receiver name arg` or `receiver[index]`, that no member and no
  extension in scope takes fires when the receiver's class and each of
  its supertypes are declared and exactly one extension function of the
  name is in a scope the file declares or writes: its own and enclosing
  local scopes, its named imports, its package and its star imports
  (`receiver_miss`). Receiver incompatibility includes unsatisfied
  invariant type arguments of an inner class or its enclosing class
  (`SPC-0550`). The default imports are no such scope: kotlinc skips a
  default import whose receiver doesn't fit, so a call that only
  default-imported extensions of the name match, such as `sheet.trim()`
  on a class of the project, reports `K06004`. Two or more such
  extensions across those scopes report `K11003` (`NONE_APPLICABLE`). An
  `expect` function beside `actual` ones of the name doesn't count,
  since the `actual` stands for the pair. A call a loop or a
  destructuring declaration desugars to reports `K06004`. An operator
  reports as a call through its receiver does, at the operator.
  (REQ-5861, REQ-6456)
- Message:
  `"Candidate '{0}' is inapplicable because of a receiver type mismatch. Call it on a compatible receiver, or import the correct extension."`,
  where `{0}` is the accessed member name.
- Emission: inference (`crates/vlie-infer/src/walk/resolve.rs` for a
  property access, `crates/vlie-infer/src/walk/call.rs` for a call); FIR
  `UNRESOLVED_REFERENCE_WRONG_RECEIVER`.

### K06012 CallableReferenceLhsNotAClass

- Trigger: in `infer_kotlin_callable_ref`, a `::Name` callable reference
  with no receiver and no type qualifier resolves to an annotation class
  (`DeclKind::AnnotationDecl`); a plain `::ClassName` for a normal class
  is a valid constructor reference. (REQ-5862)
- Message:
  `"The left-hand side of '::' must be a class, or a value that declares the referenced member. Provide a class or a receiver that declares the member."`
- Emission: inference (`crates/vlie-infer/src/walk/callable_ref.rs`);
  FIR `CALLABLE_REFERENCE_LHS_NOT_A_CLASS`,
  `CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR`.

### K06013 DeserializationError

- Trigger: a named import (`import p.Foo`) resolves through the
  classpath index (`classpath_type_id_from` mints a `TypeId`), and
  `classpath_class_corrupt` finds that `lookup_class_stub`, backed by
  `vlie_stubs::parse_class_from_bytes`, returns `None` for the copy the
  importing compilation reads. Corrupt classes reached solely via star
  imports (`import p.*`) or unimported and transitive references are not
  probed by `file_import_map`. (REQ-5863)
- Message:
  `"Cannot read the class file for '{0}' — it is corrupt, truncated, or was compiled with an incompatible tool version. Check the dependency on the classpath."`
- Emission: `file_import_map` (`crates/vlie-resolve/src/import_map.rs`);
  FIR `DESERIALIZATION_ERROR`. Verified by byte-level unit tests over
  hand-built temporary JARs in `crates/vlie-resolve/src/import_map.rs`
  rather than source-only gold snapshots because the gold harness has no
  per-fixture classpath to corrupt while `vlie-stubs` parses raw class
  bytes (mirroring Java's `J04005` strategy); gold fixtures can
  supplement or supersede these unit tests if the gold harness supports
  per-fixture classpath or JAR injection.

### K06014 MissingDependencyClass

- Trigger: a named import (`import p.Foo`) resolves to a classpath type
  whose stub loads, and `classpath_class_missing_dependency` finds one
  of its immediate declared superclass or interfaces unresolvable by
  `vlie_def::resolve_type_id` (source first, then classpath). Deeper
  transitive gaps and missing dependencies reached solely via star
  imports (`import p.*`) or unimported references are not flagged by
  `file_import_map`. (REQ-5864)
- Message:
  `"'{1}' depends on '{0}', which is missing from the classpath. Add the transitive dependency that declares '{0}'."`,
  where `{0}` is the missing dependency and `{1}` is the imported class.
- Emission: `file_import_map` (`crates/vlie-resolve/src/import_map.rs`);
  FIR `MISSING_DEPENDENCY_CLASS`, `MISSING_DEPENDENCY_SUPERCLASS`.
  Verified by byte-level unit tests over hand-built temporary JARs in
  `crates/vlie-resolve/src/import_map.rs` for the same
  classpath-injection reason as `K06013`.

### K06015 ConventionCallAmbiguity

- Trigger: `lookup_operator` (`crates/vlie-infer/src/walk/delegate.rs`)
  resolves a convention over the receiver's `members_over_type_closure`,
  one candidate per distinct owner, and finds two or more with the
  required arity.
- Delegate facet (`check_delegate_contract` in
  `crates/vlie-infer/src/walk/delegate.rs`): `provideDelegate` arity 2,
  `getValue` arity 2, and for a `var`, `setValue` arity 3; a `vararg`
  candidate counts as applicable.
- For-loop facet (`check_for_loop_convention_ambiguity` in
  `crates/vlie-infer/src/walk/convention.rs`): `iterator` arity 0 over
  the iterable, then `hasNext` and `next` arity 0 over `iterator`'s
  return type, all from the one synthetic `iterator` call; an ambiguous
  or unresolvable `iterator` stops the chain.
- Destructuring facet (`check_componentn_convention_ambiguity` in
  `crates/vlie-infer/src/walk/convention.rs`): each `componentN` arity
  0, checked per position.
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
- Emission: inference (`crates/vlie-infer/src/walk/delegate.rs`, invoked
  by `crates/vlie-infer/src/walk/convention.rs`); FIR
  `DELEGATE_SPECIAL_FUNCTION_AMBIGUITY`, `ITERATOR_AMBIGUITY`,
  `HAS_NEXT_FUNCTION_AMBIGUITY`, `NEXT_AMBIGUITY`,
  `COMPONENT_FUNCTION_AMBIGUITY`.

### K06016 ContextSensitiveResolutionAmbiguity

- Trigger: in Kotlin or KotlinScript, `infer_pat`
  (`crates/vlie-infer/src/walk/flow.rs`) calls `resolve_when_shorthand`
  (`crates/vlie-infer/src/walk/resolve.rs`) for a `when` arm's
  single-segment path. The subject's applied type supplies enum
  constants and singleton `object` leaves reachable through sealed
  subtypes. The traversal uses `vlie_infer::kotlin_sealed_subtypes`,
  shared with CFG coverage, which follows named workspace subtype edges
  for Kotlin source declarations, Kotlin sealed-subclass metadata for
  binaries, and resolved Java permits for Java declarations. It visits
  each type at most once and traverses only sealed intermediates. Each
  matching object is a candidate, and a unique object resolves as a
  value of its own type when there is no competing ordinary value
  (REQ-8525). An unrelated name continues through ordinary resolution.
  The value lookup accepts locals, captured locals, fields, properties
  (including top-level and script properties), and enum entries.
  Functions and constructors do not compete or stop the value scope
  walk. A distinct ordinary value conflicts with an enum or sealed
  shorthand candidate. For sealed shorthand, when the value lookup is
  empty, a visible classifier that denotes an object or companion value
  also competes. Classifier and enum-owner identities are compared in
  the current compilation view, so an import of the same leaf or an
  enclosing enum's own entry (such as inside an enum companion
  extension) is unambiguous. Multiple matching sealed objects also
  conflict. The check applies to single-segment conditions only.
  (REQ-5866)
- Message:
  `"Context-sensitive resolution is ambiguous. Qualify the name explicitly, e.g. '{0}.{1}'."`
- Emission: inference (`crates/vlie-infer/src/walk/resolve.rs`); FIR
  `CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY` (K2).

### K06017 AmbiguousContextArgument

- Trigger: `check_ambiguous_context_argument`
  (`crates/vlie-infer/src/walk/call.rs`), invoked after selecting a
  bare, member, or ordinary extension call through a lambda receiver,
  counts for each of the resolved callee's `context_params` how many of
  the nearest enclosing function's or method's own `context_params`
  (`enclosing_context_params`) are subtypes of the required type via
  `SubtypeChecker`, and fires when more than one match. `context_params`
  are collected by `collect_kt_context_params` from
  `KtContextReceiverList`. A lambda shares its enclosing function's
  body; an anonymous-class method's clause and outer functions two or
  more levels away are not read; zero matches does not fire. (REQ-5867)
- Message:
  `"Ambiguous context argument: more than one context receiver matches. Disambiguate the context parameters."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `AMBIGUOUS_CONTEXT_ARGUMENT`,
  `AMBIGUOUS_CALL_WITH_IMPLICIT_CONTEXT_RECEIVER` (Kotlin 2.4+).

## Failure paths

- `K06001`, `K06004`: the node types as `TypeKind::Error` (absorbing),
  and `K06004` records considered candidates for a did-you-mean quick
  fix.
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
- `K06013`, `K06014`: the import binds to the classpath type so uses
  resolve, import resolution never aborts, and a missing supertype types
  as `TypeKind::Error`.
