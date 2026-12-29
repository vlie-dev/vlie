---
id: SPC-1680
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6401,
    REQ-6402,
    REQ-6403,
    REQ-6404,
    REQ-6405,
    REQ-6406,
    REQ-6407,
    REQ-8517,
    REQ-8518,
  ]
---

# Kotlin smart-cast diagnostics (K17)

## Status

| Metric            | Value                                                                                                                                                                      |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `17` (`smart-casts`, compiler rule)                                                                                                                                        |
| Implemented codes | `7` (`K17001`–`K17007`; severity: `7` errors, `0` warnings)                                                                                                                |
| Counterparts      | `7` mapped, `0` unmapped in `kind.rs`                                                                                                                                      |
| Gold fixtures     | `155` (`K17001`: 22 and 2 near misses, `K17002`: 4 and 1 near miss, `K17003`: 5, `K17004`: 8, `K17005`: 18 and 12 near misses, `K17006`: 8 and 5 near misses, `K17007`: 4) |
| Emitting crate    | `vlie-infer` (`crates/vlie-infer/src/walk/resolve.rs`, `crates/vlie-infer/src/walk/flow.rs`)                                                                               |

## Scope

Theme `17` covers Kotlin smart casts that a read requires but that are
unsound because the narrowed binding is unstable and could change
between the check (`if (x != null)`, `is`) and the use. It defines seven
implemented error codes (`K17001` through `K17007`), one per stability
reason.

## Boundary

- Every code in this theme is a model by-product of `vlie-infer`,
  emitted during the inference walk
  (`crates/vlie-infer/src/walk/resolve.rs` and
  `crates/vlie-infer/src/walk/flow.rs`).
- `kotlinc` reports member and captured-local stability failures through
  FIR `SMARTCAST_IMPOSSIBLE` (distinguished by reason description) plus
  `SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER`; Vlie assigns each
  stability reason its own code (`K17001`–`K17007`, including `K17004`
  even though `kotlinc` has no distinct reason description for open
  properties) instead of one umbrella code with a free-text reason
  argument.
- **Per-reason split rationale and trade-off**: Each instability reason
  routes to a distinct quick-fix (such as copying to a local `val`,
  hoisting before a lambda, or sealing a class or property) and needs
  independent suppression granularity (matching the `K16001`/`K16002`
  delegation split); quick fixes cannot reliably key on free-text
  message arguments. The trade-off is that this split breaks 1:1 mapping
  with `kotlinc`'s single `SMARTCAST_IMPOSSIBLE` factory and requires
  suppressing multiple codes to silence all smart-cast failures.
- A write smart casts a local variable to the type of the value it
  stores (`SPC-0560`), so a read after it needs no check. A variable
  that a closure reassigns gets no such smart cast, and its reads report
  no code of this theme for it.
- An implicit invoke on a nullable local callee whose narrowing does not
  reach non-null reports `K12006` UnsafeImplicitInvokeCall (theme `12`)
  rather than `K17006`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                                        | Level | Lint | Counterpart (`kind.rs`)                                                               | Target          | Stage          |
| -------- | ---------------------------------------------- | ----- | ---- | ------------------------------------------------------------------------------------- | --------------- | -------------- |
| `K17001` | `KMutablePropertySmartcastImpossible`          | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17002` | `KCustomGetterSmartcastImpossible`             | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17003` | `KDelegatedPropertySmartcastImpossible`        | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17004` | `KOpenPropertySmartcastImpossible`             | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17005` | `KCapturedVariableSmartcastImpossible`         | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE"]`                                                     | local `var`     | type inference |
| `K17006` | `KSmartcastImpossibleOnImplicitInvokeReceiver` | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`                         | local `var`     | type inference |
| `K17007` | `KCrossModulePropertySmartcastImpossible`      | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |

### Shared machinery

- `TypeRefinementMap` (`crates/vlie-infer/src/refinements.rs`) keys
  local facts by `BindingId` and property facts by receiver identity and
  property name. `resolve_narrow_target` selects the same key for
  implicit and explicit reads of a single receiver, including labeled
  `this` (`SPC-0560`). Facts transferred from a non-null safe-call or
  safe-cast result use these same keys and stability checks.
- `resolve::member_smartcast` (`crates/vlie-infer/src/walk/resolve.rs`),
  invoked for `ResolvedName::Member` and `ResolvedName::Extension`
  single-segment paths and (through `resolve::field_smartcast`) for
  field-access reads, `this.x` and qualified paths `a.x` and `a.b.x`
  (`SPC-0560`), checks for an active narrowing first and only then
  queries `member_property_stability` or
  `narrow_places::receiver_chain_stability`. It narrows a `Nullable` or
  platform (`Unknown`) member property and records any stability error
  (naming the offending intermediate or leaf property) in
  `unstable_smartcasts`. For a `Nullability::NotNull` property, it
  narrows directly when stable; when unstable, it keeps the declared
  type and records an `UnstableTypeTest` so a field access, call
  receiver (before wrong-arity recovery), call argument, or typed
  initializer that fails on the declared type and succeeds on the
  narrowed type emits the stability code instead. The field and call
  recovery searches the components of a narrowed intersection in the
  ordinary lookup order. It returns the base type unchanged when the
  expression is an assignment target, which is a write to which no
  narrowing applies.
- `resolve::local_smartcast` (`crates/vlie-infer/src/walk/resolve.rs`),
  invoked for `Path` (`infer_path`) and `LocalRef`
  (`walk::expr::eval_one`) reads, defers `K17005` stability checks for
  bindings with candidate closure writes (`pending_local_smartcasts`,
  keyed by `ExprId` with `declared: Type` and `suppress_diagnostic`)
  until `InferenceContext::fixup`, where `captured_mutable_locals`
  judges every recorded read against the body's complete
  `in_place_closures` set and grounded stored-value types, clears
  `InferenceResult::smart_casts` for every unstable read (`SPC-0560`),
  and emits `K17005` only when `suppress_diagnostic` is false. It is not
  applied to a plain assignment target (looking through `Annotated`). An
  update also reads its target and can require a smart cast when the
  operator depends on the narrowed type.
- **Consumer-demand settlement** (`flow::settle_unstable_in_any_value`,
  `flow::settle_unstable_in_nullable_value`,
  `flow::settle_unstable_for_expected_type`,
  `flow::settle_unstable_untyped_local_init`,
  `call::settle_unstable_smartcast_arguments`,
  `invoke::settle_function_value_args`,
  `entry::settle_kotlin_lambda_returns`): applies uniformly to pending
  member-property reports (`unstable_smartcasts`, `K17001`–`K17004`,
  `K17007`) and captured-local reports (`pending_local_smartcasts`,
  `K17005`, setting `suppress_diagnostic` without removing the deferred
  stability record; `K17006` is never suppressed):
  - **Any-type consumers** (`Any?` — string templates,
    `==`/`!=`/`===`/`!==`, `is`, `as`/`as?`, `when` subject) settle both
    member-property and `K17005` reports on their value-producing tails.
  - **Nullability-relaxing consumers** (`?:`, safe-call receiver, or a
    nullable `if` branch) settle member-property reports and
    pure-nullability `K17005` narrowings, while preserving type-test
    narrowings.
  - **Expected-type consumers** (typed local initializers, assignments,
    root-function returns in `walk/expr.rs`, each lambda's owned
    explicit returns and normal-exit tails including `try` body and
    `catch` tails in `entry::settle_kotlin_lambda_returns` via
    `walk/func.rs`'s return-frame ownership, implicit and explicit
    `.invoke(...)` function-value calls, and resolved member/constructor
    arguments mapped through `kotlin_call::effective_kotlin_parameters`
    and `vlie_def::map_kotlin_arguments` so source, binary, and
    inherited defaults plus positional, named, spread, and nested-array
    `vararg` slots obtain their formal target once) settle a read when
    its declared type is a subtype of every candidate's expected type
    (or when the expected type contains an error), and revert unstable
    reads to their declared type so downstream assignments do not
    inherit an impossible narrowing. A `Unit` lambda ignores its
    normal-exit tail values while keeping explicit returns checked
    against its target. For a method-owned type parameter with no
    explicit type arguments or with Java platform nullability (`T!`),
    demand is judged against the parameter's declared upper bound
    (`Candidate::type_params` bounds when present, with the parameter's
    nullability) rather than a type argument inferred from the read's
    own narrowing.
  - **Untyped local initializers** (`val s = x`,
    `val s = if (c) x else "z"`,
    `val s = when (k) { 1 -> x; else -> "z" }`) settle unstable reads
    across every value-producing tail (`Block`, `If`, `Match`,
    `Annotated`, `Opaque`), revert those reads to their declared types,
    and recompute enclosing branch LUBs so the new local binding
    receives its declared nullable or supertype type.
- `flow::assertion_operand` types a non-null assertion (`!!`) from the
  declared type of a local read when its narrowing may be unstable,
  including through transparent operands. A stable narrowing contributes
  its type directly. Call-argument closures awaiting classification
  distinguish possible from established instability. For an undecided
  read, an expected type that needs only the narrowed result registers a
  deferred `K17005` check; otherwise the declared non-null result
  carries the narrower alternative in `unstable_type_tests`. Call and
  property lookup and initializer typing share the demand-driven
  type-test mechanism: only a consumer that succeeds on the narrowed
  alternative and fails on the declared result demands the deferred
  check. The original read anchors remaining stability checks. A
  selected parameter that accepts the declared result settles the check.
  When instability is established during the walk, the ordinary type or
  call-application mismatch reports a consumer that needs a narrower
  type than the declared non-null result.
- `flow::check_unsafe_implicit_invoke`
  (`crates/vlie-infer/src/walk/flow.rs`) checks a bare-call local callee
  (`g`), reporting `K12006` when the narrowed type stays `Nullable` and
  deferring `K17006` to `fixup` via `pending_local_smartcasts` when the
  base type is `Nullable`, the narrowing reaches non-null, and the
  binding has candidate closure writes.

- `resolve::member_callee_cast`
  (`crates/vlie-infer/src/walk/resolve.rs`) and
  `invoke::invoke_member_callee`
  (`crates/vlie-infer/src/walk/invoke.rs`) check a member property
  called as a value, bare (`f()`), through `this` (`this.f()`), or
  through a qualified receiver (`c.f()`). A stable one is called at its
  narrowed type. An unstable one holds a deferred `CalleeCast`
  diagnostic and commits its stability code only when the invocation
  fails on the declared type (or the declared type is nullable with no
  nullable-receiver `invoke` extension) and applies on the narrowed type
  (`TypeKind::Function` or `operator fun invoke`), avoiding speculative
  diagnostics when another overload or extension wins.

### Member-property codes

Each member-property code applies at an unqualified read (`x`), an
explicit `this.x` read, a read through a qualified path (`a.x` or
`a.b.x`, including when an intermediate property along the chain is
unstable), and the implicit invoke of a nullable function value (`x()`
or `a.x()`). For a `DeclOrigin::Source` owner,
`member_property_stability` checks in order: `is_var`,
`has_custom_getter`, `has_delegate`, then whether a subclass can
override the property (`member_is_open`): it is `open` or `abstract`, it
is a member of an interface, or it is an `override` not marked `final`
in an `open`, `abstract` or `sealed` class. For a non-`Source` owner, it
reports `K17007` whenever `member_is_kotlin_property` is true.

#### K17001 MutablePropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source
  member property declared `var`. Pending `K17001`–`K17004`/`K17007`
  reports wait in `InProgressResult::unstable_smartcasts` and are
  settled by the shared consumer-demand rules in **Shared machinery**
  (any-type, nullability-relaxing, expected-type, and untyped-local
  consumers). The value of a safe call `x?.p` is nullable, so a read of
  `p` there needs no non-null smart cast, and only one to another class
  waits for the use of the whole safe call. Any report no consumer
  settles is emitted when the body's inference finishes. Equality
  operands, a Kotlin `when` subject, and `when` equality entries take
  the property's declared type when the stability report is dropped, so
  an unstable property read cannot prove another receiver non-null
  through a comparison. (REQ-6401)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the
  property-read expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is a mutable 'var' that could change. Copy it to a local 'val' first, then use that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`
  in `kind.rs` (`MUTABLE_PROPERTY`).

#### K17002 CustomGetterSmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source
  `val` member property with a custom getter (`has_custom_getter`).
  (REQ-6402)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the
  property-read expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is a property with a custom getter. Copy it to a local 'val' first, then use that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`
  in `kind.rs` (`PROPERTY_WITH_GETTER`).

#### K17003 DelegatedPropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source
  delegated `val` member property (`has_delegate`) without a custom
  getter. (REQ-6403)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the
  property-read expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is a delegated property. Copy it to a local 'val' first, then use that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`
  in `kind.rs` (`DELEGATED_PROPERTY`).

#### K17004 OpenPropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source
  `val` member property that a subclass can override, with no custom
  getter or delegate: one marked `open` or `abstract`, a property of an
  interface, or an `override` not marked `final` in a class that can be
  subclassed. An `override` in a final class, and a `final override`,
  are stable. (REQ-6404)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the
  property-read expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is an open property that a subclass could override. Copy it to a local 'val' first, then use that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`
  in `kind.rs` (open/abstract properties).

#### K17007 CrossModulePropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a Kotlin
  property whose owner resolves through classpath bytecode
  (`DeclOrigin::Bytecode` / non-`Source`) and
  `DeclProvider::member_is_kotlin_property` returns true, regardless of
  whether the property is `val`, `var`, delegated, or has a custom
  getter. Plain Java fields return false from
  `member_is_kotlin_property` and are skipped. (REQ-6407)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the
  property-read expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is a property declared in a separately-compiled module, which could change independently. Copy it to a local 'val' first, then use that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`
  in `kind.rs` (properties declared in another module).

### K17007 supporting resolution

- `TypeDecl` serves bytecode member types and property identities from
  the stub, including Kotlin metadata and generic type arguments. The
  smart-cast check reads the same member index as ordinary type lookup.
- `member_type_from_index` and `lookup_field_in_type` in
  `crates/vlie-infer/src/walk/resolve.rs` read `member_type_ref` for
  non-`Source` owners so both unqualified reads and `this`-qualified
  reads of members inherited from classpath bytecode ancestors resolve
  to their declared types. Bytecode-origin member-type resolution lives
  in these general lookup paths rather than in a smart-cast-only helper
  because bytecode owners otherwise fall through to `TypeKind::Error` on
  every member read before smart-cast checks run. (REQ-8518)
- `BytecodeTypeDecl::member_is_kotlin_property` returns true for
  `vlie_stubs::MemberKind::Property` members decoded from `@Metadata`
  and for `MemberKind::Field` members named as the `backing_field` of a
  decoded property on the same class. Checking both kinds is required
  because `@Metadata` enrichment appends `MemberKind::Property`
  alongside the JVM backing field rather than replacing it so Java
  callers continue to see JVM fields and accessors.
- `member_smartcast` narrows `Nullability::Unknown` (bytecode platform
  types) as well as `Nullability::Nullable` to its non-null form,
  whatever the property's stability.

### Local codes

#### K17005 CapturedVariableSmartcastImpossible

- **Trigger**: a read (`Path` or `LocalRef`) where an active narrowing
  changes the type of a local `var` that a closure reassigns, when the
  read is unstable as **Position** describes. (REQ-6405, REQ-8517)
- **Capture scan**: `compute_captured_mutated_locals`
  (`crates/vlie-infer/src/refinements/writes.rs`) runs once per Kotlin
  body before the inference walk and returns `CapturedLocals`: each
  captured binding with its capturing writes, each with the closure it
  runs in and the body and expression that store the value. A write is
  an `Assign`, `CompoundAssign`, or increment/decrement whose target
  names a mutable local of the body. It captures the local when it can
  run after the code around it, following kotlinc's
  `FirLocalVariableAssignmentAnalyzer`:
  - The write is inside an `Expr::Lambda` (a lambda literal or a local
    function) that the local's declaring scope strictly encloses. The
    closure is the outermost such lambda. A lambda passed as a call
    argument is entered where the call's other arguments end, because
    kotlinc resolves a call's lambda arguments after the others.
  - The write is in a member body of a class the body declares, which
    `vlie_hir::inner_class_bodies` lists at any depth: a method
    (`InnerMember::Method`) of an anonymous object, any member body of a
    local class (method, constructor, `init` block, property
    initializer, accessor), a body inside a class that a lambda of an
    intermediate member body creates, or a lambda inside any member
    body. The closure is entered at the outermost lambda of the scanned
    body around the class's declaration, or else at the declaration or
    creation of the outermost class around the member.
  - A write written directly in an anonymous object's `init` block,
    property initializer (`InnerMember::ClassInit`,
    `InnerMember::Property`), or accessor (`InnerMember::Accessor`)
    captures nothing, because kotlinc runs the first two in place and
    records no capture for an accessor body.
- **Stored values**: a capturing write breaks a smart cast when its
  stored type fails Kotlin's subtype check against the narrowed type,
  following kotlinc's `allAssignmentsPreserveType`. Flexible Java
  platform types participate in that check. A resolved error type
  carries its own diagnostic and does not cause a second stability
  error. A write unresolved at the read, or one with no value type
  (including `plusAssign`), cannot establish preservation. An operator
  receiver needs no smart cast if selecting the operator on its declared
  type yields the same applicable function. A prefix update's implicit
  post-write read yields the declared local type when its candidate
  narrowing is unstable. First-stage inference records grounded
  assignment values, including write-back operator results. Completion
  loads these values and revalidates member bodies against supplied
  lexical environments and the ordered capture relation. It repeats
  validation when the enclosing walk's binding types, facts, local
  assignment values, or in-place classification changes. A type varying
  around a repeated validation state is unresolved. The completed result
  retains the capture value types and in-place classification for member
  reads; omitted type inference also consumes completed inference. Both
  codes use the same subtype and closure-position checks. A direct
  untyped copy requires variable identity stability even when the value
  type is preserved.
- **Name resolution in member bodies**: a write target in a member body
  counts only when it is a single-segment `Path` that names no local of
  the member body itself, and `vlie_resolve::captured_local` resolves
  it, through the capture-site chain innermost body first, to a local of
  the scanned body. A local of an intermediate member body shadows the
  scanned body's local. A qualified target such as `this.x` names no
  local. An unqualified name that a member of the class declares or
  inherits still resolves to the enclosing local, because Kotlin
  resolves locals of enclosing bodies before members of implicit
  receivers. The scan reads lowered bodies and scope trees
  (`vlie_hir::function_body`). The completing pass reads member
  first-stage inference and supplies the declaring body's lexical
  environment explicitly for member revalidation. Members share the
  declaring body's capture relation, with their own resolved writes
  overriding its stored values during a walk. Validation updates only
  the indexed writes of each member and supplies only lexical ancestors.
  Completed members reuse the cached relation of their declaring body.
  There is no dependency back into the enclosing completing query from
  that revalidation. Salsa tracks the lowered body and assignment value
  types so edits recompute the affected stability checks.
- **Position**: `CapturedLocals::is_unstable` judges each narrowed read.
  A read is unstable when it starts after the closure of a capturing
  write that breaks its narrowing is entered, the outermost lambda
  around the write that does not run in place or the class around a
  member-body write, or when it is inside a closure that the local's
  declaring scope encloses and that does not run in place, since such a
  closure can run after any narrowing-breaking capturing write. A
  closure runs in place when it is a lambda argument whose every callee
  candidate declares `callsInPlace` of any kind for its parameter, or
  inlines it (an `inline` function whose parameter is neither `noinline`
  nor `crossinline`); `walk/contracts.rs` records these in
  `in_place_closures`. Any other narrowed read keeps its smart cast,
  including a read before the first capturing closure and a read in an
  in-place lambda such as `run { }` or `forEach { }`. A `var` declared
  and reassigned within the same lambda, or only read by a closure, is
  not captured. Position is resolution order: the body's ordinary call
  arguments precede its delayed lambdas, and the written order
  distinguishes two lambda arguments of one call. A class transfers its
  declaration facts and the enclosing capture relation to its members; a
  member read tests the same ordered writes, including those unresolved
  at its read. The read's consumer settles stability through the same
  demand mechanism as a local read. Facts about properties through a
  reassignable local still require stable receiver identity.
- **In-place lambdas**: a write in a lambda that runs in place, through
  a `callsInPlace` contract (from `@kotlin.Metadata` or a source
  `contract { ... }` block, including `InvocationKind.UNKNOWN`) or an
  inlined parameter, captures nothing when every lambda around it runs
  in place, including a direct anonymous-object `init` block or property
  initializer inside an in-place lambda
  (`run { object { init { x = null } } }`), so `K17005` reports no read
  after `run { x = "a" }`, as kotlinc reports none. Receiverless
  in-place calls are preclassified before the walk, and
  `K17005`/`K17006` stability settles at `fixup` once
  `in_place_closures` covers every call in the body.
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the local-read
  expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible because '{1}' is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE"]` in `kind.rs`
  (`CAPTURED_VARIABLE`).

#### K17006 SmartcastImpossibleOnImplicitInvokeReceiver

- **Trigger**: in `flow::check_unsafe_implicit_invoke`, a bare call
  (`g`) invokes a local binding of nullable function type whose
  narrowing reaches non-null, at a call that the `K17005` capture scan
  and position rule judge unstable. A member-property callee reports its
  member-property code instead (`member_callee_cast`). (REQ-6406,
  REQ-8517)
- **Structural separation**: `K17006` stays separate from `K17005`
  because `Expr::Call` carries no callee `ExprId` for a bare
  implicit-invoke call (`g`), so stability is checked in
  `flow::check_unsafe_implicit_invoke` rather than
  `resolve::local_smartcast`. An explicit assertion followed by
  invocation (`g!!()`) uses the assertion result as its receiver and
  needs no implicit non-null refinement of the captured local.
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`); anchored on the call
  expression.
- **Message template**:
  `"Smart cast to '{0}' is impossible for the implicit 'invoke' receiver '{1}' because it is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then call that."`
- **Counterpart**:
  `kotlinc["SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` in
  `kind.rs`.

### Conditions

Each condition the theme's rules have, and so each fixture those codes
need (`REQ-9433`). A near miss is a condition the reference compiler
accepts, tested by a fixture that names it with `//! tests:` and expects
nothing.

| Code     | Condition                                    | What the fixture shows                                                                                                                                                                     |
| -------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K17001` | `qualified-leaf`                             | a mutable `var` property read through a stable qualified path `b.name`                                                                                                                     |
| `K17001` | `intermediate-chain`                         | a `val` property read through an unstable `var` intermediate property `c.inner.text`, naming `inner`                                                                                       |
| `K17001` | `non-null-type-test`                         | a non-null `var` property under `is` demanded by an overloaded call receiver, call argument, or typed initializer                                                                          |
| `K17001` | `implicit-invoke`                            | a bare, `this`-qualified, or qualified `var` property invoked as a function or `operator fun invoke` value                                                                                 |
| `K17001` | `non-null-parameter`                         | a guarded nullable `var` property passed to a non-null parameter, including reordered named, `vararg`, spread, or explicit `.invoke` arguments                                             |
| `K17001` | `non-null-lambda-return`                     | a guarded nullable `var` property returned from a lambda (via labeled return, loop, or `try`/`catch` tail) targeting a non-null return type                                                |
| `K17001` | `member-call-receiver`                       | a guarded nullable `var` property dereferenced as a member-call receiver                                                                                                                   |
| `K17001` | `mutable-receiver`                           | a mutable nullable receiver property dereferenced after a safe-call result equals a non-null operand                                                                                       |
| `K17001` | `before-explicit-write`                      | a guarded `var` property read before an explicit `this.p = null` write                                                                                                                     |
| `K17001` | `before-implicit-write`                      | a guarded `this.p` property read before an implicit `p = null` write                                                                                                                       |
| `K17001` | `before-loop-write`                          | a guarded `var` property read before a loop body that reassigns `this.p`                                                                                                                   |
| `K17001` | `other-receiver-write-keeps-extension`       | writing `this@Enclosing.p` leaves the extension receiver's `this.p` narrowing active                                                                                                       |
| `K17001` | `implicit-extension-still-narrowed`          | writing `this@Enclosing.p` leaves the implicit extension receiver's `p` narrowing active                                                                                                   |
| `K17001` | `enclosing-receiver-only`                    | guarding `this@Enclosing.p` narrows only `this@Enclosing.p` and not the extension receiver                                                                                                 |
| `K17001` | `loop-write-on-other-receiver`               | a loop write to `this@Enclosing.p` preserves the extension receiver's `this.p` narrowing                                                                                                   |
| `K17001` | `same-type-dispatch-only`                    | in `Same.distinct()`, guarding `this@Same.p` narrows only the dispatch receiver and not the extension receiver of the same type                                                            |
| `K17001` | `contract-on-extension`                      | `checkNotNull(this@fn.p)` narrows the extension receiver's `this.p`                                                                                                                        |
| `K17001` | `contract-on-implicit-extension`             | `checkNotNull(this@fn.p)` narrows the implicit extension receiver's `p`                                                                                                                    |
| `K17001` | `dispatch-alias-bare`                        | guarding `this@Same.p` narrows bare `p` on the same dispatch receiver                                                                                                                      |
| `K17001` | `dispatch-alias-this`                        | guarding `this@Same.p` narrows `this.p` on the same dispatch receiver                                                                                                                      |
| `K17001` | `mutable-lambda-receiver-property`           | guarding a mutable `var` property on a lambda receiver and reading it by bare name                                                                                                         |
| `K17001` | `write-to-other-lambda-receiver-keeps-outer` | a loop write to a bare `var` property on an inner lambda receiver preserves an outer lambda receiver's narrowing                                                                           |
| `K17001` | `nullable-use`                               | near miss: a guarded nullable `var` property used in nullable/untyped initializers, assignments, returns, comparisons, `is`, templates, or nullable params                                 |
| `K17001` | `declared-type-suffices`                     | near miss: a non-null `var` property under `is` whose declared type satisfies the call receiver, call argument, or initializer                                                             |
| `K17001` | `rejected-invoke-extension-wins`             | near miss: an inapplicable `var` property invoke candidate that yields cleanly to an applicable extension function                                                                         |
| `K17001` | `named-nullable-argument`                    | near miss: a guarded nullable property passed by name to a nullable parameter of a function or constructor                                                                                 |
| `K17002` | `nullable-when-subject`                      | near miss: a guarded custom-getter property used as the nullable subject of `when`                                                                                                         |
| `K17002` | `implicit-invoke`                            | a custom-getter nullable function property invoked directly after a null check                                                                                                             |
| `K17003` | `implicit-invoke`                            | a delegated nullable function property invoked directly after a null check                                                                                                                 |
| `K17003` | `non-null-lambda-return`                     | a guarded nullable delegated property returned from a lambda targeting a non-null Kotlin return type                                                                                       |
| `K17004` | `interface-property`                         | an implicitly open interface property read through `this` or a qualified receiver under `is`                                                                                               |
| `K17004` | `override-property`                          | an `override val` property in an open class read under `is` for field access and method call                                                                                               |
| `K17004` | `implicit-invoke`                            | an open nullable function property invoked directly after a null check                                                                                                                     |
| `K17004` | `final-override`                             | near miss: an `override val` in a final class or a `final override val` in an open class                                                                                                   |
| `K17007` | `non-null-type-test`                         | a non-null classpath Kotlin property (`Pair.first`) demanded under `is`                                                                                                                    |
| `K17007` | `implicit-invoke`                            | a nullable function-typed classpath Kotlin property (`Pair.first`) invoked directly after a null check                                                                                     |
| `K17007` | `declared-type-suffices`                     | near miss: a non-null classpath Kotlin property under `is` whose declared type satisfies the return                                                                                        |
| `K17005` | `lambda-write`                               | a lambda that reassigns the local                                                                                                                                                          |
| `K17005` | `nested-lambda-write`                        | a lambda nested in another lambda that reassigns the local                                                                                                                                 |
| `K17005` | `local-function-write`                       | a local function that reassigns the local                                                                                                                                                  |
| `K17005` | `anonymous-object-method-write`              | a method of an anonymous object, created after the guard, that reassigns the local; an edit that drops the write clears it                                                                 |
| `K17005` | `nested-anonymous-object-write`              | a method of an anonymous object nested in another object's method or `init` block                                                                                                          |
| `K17005` | `closure-in-anonymous-object-write`          | a lambda or local function inside an anonymous object's `init` block, property initializer or getter                                                                                       |
| `K17005` | `anonymous-object-in-closure-write`          | the `init` block of an anonymous object that a lambda creates                                                                                                                              |
| `K17005` | `local-class-member-write`                   | a method, `init` block, constructor, property initializer or getter of a local class                                                                                                       |
| `K17005` | `same-named-member-write`                    | an unqualified write in an object method when the object declares or inherits a member of the same name                                                                                    |
| `K17005` | `read-in-earlier-closure`                    | a narrowed read in a lambda, a `noinline` lambda argument, local function or member written before the capturing write, including postponed arguments                                      |
| `K17005` | `anonymous-object-in-place-write`            | near miss: a write directly in an anonymous object's `init` block, property initializer, getter or setter                                                                                  |
| `K17005` | `shadowed-in-member-body`                    | near miss: an object method writes its own local, a local of an enclosing object method, or `this.x`                                                                                       |
| `K17005` | `read-before-closure`                        | near miss: a narrowed read before the lambda, local function, anonymous object or local class that reassigns the local                                                                     |
| `K17005` | `read-in-in-place-closure`                   | near miss: a read in `run { }`, `forEach { }`, or the lambda of a source `inline` function or method, before the reassigning lambda                                                        |
| `K17005` | `read-in-later-argument`                     | near miss: a read in a call argument after a lambda argument that reassigns the local                                                                                                      |
| `K17005` | `written-in-in-place-closure`                | near miss: a write in an inlined lambda, `run { }` or `forEach { }`, before the read                                                                                                       |
| `K17005` | `value-stored-in-member-body`                | near miss: a member body that stores a value of the narrowed type, by assignment, `+=` or `++`                                                                                             |
| `K17005` | `type-preserving-write`                      | near miss: escaping writes in any closure kind all store subtypes of the narrowed type, including Java platform types                                                                      |
| `K17005` | `unknown-stored-type`                        | unknown: a resolved erroneous assigned value reports its own error without a stability cascade                                                                                             |
| `K17005` | `type-breaking-write`                        | an escaping write stores a wider value even when it is non-null                                                                                                                            |
| `K17005` | `operator-without-stored-type`               | an escaping augmented assignment selects an assignment operator and supplies no stored-value type                                                                                          |
| `K17005` | `operator-requires-smart-cast`               | an update in an escaping closure requires an unstable narrowing because its operator applies only to the narrowed receiver type                                                            |
| `K17005` | `read-only-capture`                          | near miss: a lambda that only reads the local                                                                                                                                              |
| `K17005` | `local-of-the-closure`                       | near miss: a `var` declared and reassigned inside the same lambda                                                                                                                          |
| `K17005` | `nullable-use`                               | near miss: a guarded captured nullable `var` used in string interpolation, `!!` after a null check or type test, `?:`, `?.`, comparisons, `is`, `as`, `when` subject, or nullable contexts |
| `K17006` | `lambda-write`                               | a lambda that reassigns the callee local, with and without an `&&` guard                                                                                                                   |
| `K17006` | `local-function-write`                       | a local function that reassigns the callee local                                                                                                                                           |
| `K17006` | `anonymous-object-method-write`              | a method of an anonymous object that reassigns the callee local                                                                                                                            |
| `K17006` | `read-in-earlier-closure`                    | an implicit invoke in a lambda, local function or member resolved before the capturing write                                                                                               |
| `K17006` | `read-before-closure`                        | near miss: an implicit invoke before the lambda that reassigns the callee local                                                                                                            |
| `K17006` | `read-in-in-place-closure`                   | near miss: an implicit invoke in `run { }` before the lambda that reassigns the callee local                                                                                               |
| `K17006` | `type-preserving-write`                      | near miss: every escaping write stores a non-null function of the narrowed type                                                                                                            |
| `K17006` | `type-breaking-write`                        | an escaping write stores a nullable function value                                                                                                                                         |
| `K17006` | `explicit-null-assertion`                    | near miss: an explicit non-null assertion on a captured nullable function followed by invocation                                                                                           |

## Failure paths

- Every member-property code (`K17001`–`K17004`, `K17007`) and `K17005`
  returns the narrowed type best effort alongside reporting, so one
  unstable smart cast does not cascade into unrelated downstream type
  errors.
- A non-null property that is unstable keeps its declared type after a
  type test so reads that need only the declared type report nothing; a
  field access, call, or typed initializer that requires the narrowed
  type emits the property's stability code and types the consumer
  against the narrowed type; a stable property takes the tested type
  directly (`SPC-0560`).
- Unresolved property owners, non-property members, and bindings without
  an active narrowing that changes their type produce no diagnostic. A
  negative type fact alone leaves the type unchanged.
