---
id: SPC-1680
artifact: spec
status: live
revised: 2026-12-20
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

| Metric            | Value                                                                                        |
| ----------------- | -------------------------------------------------------------------------------------------- |
| Theme             | `17` (`smart-casts`, compiler rule)                                                          |
| Implemented codes | `7` (`K17001`–`K17007`; severity: `7` errors, `0` warnings)                                  |
| Counterparts      | `0` mapped, `7` unmapped in `kind.rs`                                                        |
| Gold fixtures     | `20` (`K17001`–`K17006`: 3 each, `K17007`: 2)                                                |
| Emitting crate    | `vlie-infer` (`crates/vlie-infer/src/walk/resolve.rs`, `crates/vlie-infer/src/walk/flow.rs`) |

## Scope

Theme `17` covers Kotlin smart casts that a read requires but that are unsound because the narrowed binding is unstable and could change between the check (`if (x != null)`, `is`) and the use. It defines seven implemented error codes (`K17001` through `K17007`), one per stability reason.

## Boundary

- Every code in this theme is a model by-product of `vlie-infer`, emitted during the inference walk (`crates/vlie-infer/src/walk/resolve.rs` and `crates/vlie-infer/src/walk/flow.rs`).
- `kotlinc` reports member and captured-local stability failures through FIR `SMARTCAST_IMPOSSIBLE` (distinguished by reason description) plus `SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER`; Vlie assigns each stability reason its own code (`K17001`–`K17007`, including `K17004` even though `kotlinc` has no distinct reason description for open properties) instead of one umbrella code with a free-text reason argument.
- **Per-reason split rationale and trade-off**: Each instability reason routes to a distinct quick-fix (such as copying to a local `val`, hoisting before a lambda, or sealing a class or property) and needs independent suppression granularity (matching the `K16001`/`K16002` delegation split); quick fixes cannot reliably key on free-text message arguments. The trade-off is that this split breaks 1:1 mapping with `kotlinc`'s single `SMARTCAST_IMPOSSIBLE` factory and requires suppressing multiple codes to silence all smart-cast failures.
- **Reversal conditions**: Merge two per-reason codes if their quick fixes converge and become identical so separate codes stop routing to different fixes, or revisit the split if `kotlinc` merges or renames its stability reasons so the split stops mirroring the compiler.
- An implicit invoke on a nullable local callee whose narrowing does not reach non-null reports `K12006` UnsafeImplicitInvokeCall (theme `12`) rather than `K17006`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no lint category, and `Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                                        | Level | Lint | Counterpart (`kind.rs`)                                                               | Target          | Stage          |
| -------- | ---------------------------------------------- | ----- | ---- | ------------------------------------------------------------------------------------- | --------------- | -------------- |
| `K17001` | `KMutablePropertySmartcastImpossible`          | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17002` | `KCustomGetterSmartcastImpossible`             | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE"]`                                                     | member property | type inference |
| `K17003` | `KDelegatedPropertySmartcastImpossible`        | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE"]`                                                     | member property | type inference |
| `K17004` | `KOpenPropertySmartcastImpossible`             | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |
| `K17005` | `KCapturedVariableSmartcastImpossible`         | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE"]`                                                     | local `var`     | type inference |
| `K17006` | `KSmartcastImpossibleOnImplicitInvokeReceiver` | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]`                         | local `var`     | type inference |
| `K17007` | `KCrossModulePropertySmartcastImpossible`      | Error | none | `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` | member property | type inference |

### Shared machinery

- `TypeRefinementMap` (`crates/vlie-infer/src/refinements.rs`) keys local facts by `BindingId` and property facts by receiver identity and property name. `resolve_narrow_target` selects the same key for implicit and explicit reads of a single receiver, including labeled `this` (`SPC-0560`).
- `resolve::member_smartcast` (`crates/vlie-infer/src/walk/resolve.rs`), invoked for `ResolvedName::Member` and `ResolvedName::Extension` single-segment paths and (through `resolve::explicit_this_smartcast`) for explicit `this.x` `FieldAccess` expressions, checks active narrowings and queries `member_property_stability`. It returns the base type unchanged when the base type has `Nullability::NotNull`, so only `Nullable` and platform (`Unknown`) member properties narrow, and when the expression is an assignment target, which is a write to which no narrowing applies.
- `resolve::local_smartcast` (`crates/vlie-infer/src/walk/resolve.rs`), invoked for `Path` (`infer_path`) and `LocalRef` (`walk::expr::eval_one`) reads, reports `K17005` when an active narrowing changes a binding present in `captured_mutable_locals`. It is not applied to an assignment target (looking through `Annotated`), so a write to a captured `var` never reports `K17005`.
- `flow::check_unsafe_implicit_invoke` (`crates/vlie-infer/src/walk/flow.rs`) checks a bare-call local callee (`g`), reporting `K12006` when the narrowed type stays `Nullable` and `K17006` when the base type is `Nullable`, the narrowing reaches non-null, and the binding is in `captured_mutable_locals`.

### Member-property codes

Each member-property code applies at both an unqualified read (`x`) and an explicit `this.x` read. For a `DeclOrigin::Source` owner, `member_property_stability` checks in order: `is_var`, `has_custom_getter`, `has_delegate`, then `Modifiers::OPEN` or `Modifiers::ABSTRACT`. For a non-`Source` owner, it reports `K17007` whenever `member_is_kotlin_property` is true.

#### K17001 MutablePropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source member property declared `var`. (REQ-6401)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the property-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is a mutable 'var' that could change. Copy it to a local 'val' first, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` in `kind.rs` (`MUTABLE_PROPERTY`).

#### K17002 CustomGetterSmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source `val` member property with a custom getter (`has_custom_getter`). (REQ-6402)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the property-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is a property with a custom getter. Copy it to a local 'val' first, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE"]` in `kind.rs` (`PROPERTY_WITH_GETTER`).

#### K17003 DelegatedPropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source delegated `val` member property (`has_delegate`) without a custom getter. (REQ-6403)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the property-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is a delegated property. Copy it to a local 'val' first, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE"]` in `kind.rs` (`DELEGATED_PROPERTY`).

#### K17004 OpenPropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a source `val` member property marked `open` or `abstract` with no custom getter or delegate. (REQ-6404)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the property-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is an open property that a subclass could override. Copy it to a local 'val' first, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` in `kind.rs` (open/abstract properties).

#### K17007 CrossModulePropertySmartcastImpossible

- **Trigger**: a member property read requires a smart cast on a Kotlin property whose owner resolves through classpath bytecode (`DeclOrigin::Bytecode` / non-`Source`) and `DeclProvider::member_is_kotlin_property` returns true, regardless of whether the property is `val`, `var`, delegated, or has a custom getter. Plain Java fields return false from `member_is_kotlin_property` and are skipped. (REQ-6407)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the property-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is a property declared in a separately-compiled module, which could change independently. Copy it to a local 'val' first, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` in `kind.rs` (properties declared in another module).

### K17007 supporting resolution

- `TypeDecl` serves bytecode member types and property identities from the stub, including Kotlin metadata and generic type arguments. The smart-cast check reads the same member index as ordinary type lookup.
- `member_type_from_index` and `lookup_field_in_type` in `crates/vlie-infer/src/walk/resolve.rs` read `member_type_ref` for non-`Source` owners so both unqualified reads and `this`-qualified reads of members inherited from classpath bytecode ancestors resolve to their declared types. Bytecode-origin member-type resolution lives in these general lookup paths rather than in a smart-cast-only helper because bytecode owners otherwise fall through to `TypeKind::Error` on every member read before smart-cast checks run. Revisit `K17007` only if `kotlinc` stops treating separately compiled module properties as smart-cast unstable. (REQ-8518)
- `BytecodeTypeDecl::member_is_kotlin_property` returns true for `vlie_stubs::MemberKind::Property` members decoded from `@Metadata` and for `MemberKind::Field` members named as the `backing_field` of a decoded property on the same class. Checking both kinds is required because `@Metadata` enrichment appends `MemberKind::Property` alongside the JVM backing field rather than replacing it so Java callers continue to see JVM fields and accessors; this sibling check simplifies to `MemberKind::Property` alone if `@Metadata` enrichment ever replaces backing fields instead of appending beside them.
- `member_smartcast` bails only on `Nullability::NotNull`, allowing `Nullability::Unknown` (bytecode platform types) as well as `Nullability::Nullable` to narrow through `strip_nullable`.

### Local codes

#### K17005 CapturedVariableSmartcastImpossible

- **Trigger**: `compute_captured_mutated_locals` (`crates/vlie-infer/src/refinements/writes.rs`) walks the function body once, tracking enclosing `ScopeKind::Lambda` scopes (including local functions lowered to `Expr::Lambda`), and marks a local binding captured when an `Assign`, `CompoundAssign`, or increment/decrement targets it from inside a lambda strictly enclosed by the binding's declaring scope. Any read (`Path` or `LocalRef`) where an active narrowing changes that binding's type reports `K17005`. A `var` declared and reassigned within the same lambda is not marked captured. (REQ-6405)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/resolve.rs`); anchored on the local-read expression.
- **Message template**: `"Smart cast to '{0}' is impossible because '{1}' is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then use that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE"]` in `kind.rs` (`CAPTURED_VARIABLE`).

#### K17006 SmartcastImpossibleOnImplicitInvokeReceiver

- **Trigger**: in `flow::check_unsafe_implicit_invoke`, a bare call (`g`) invokes a local binding of nullable function type whose narrowing reaches non-null while the binding is in `captured_mutable_locals`. Member-property callees are not checked. (REQ-6406)
- **Structural separation and reversal**: `K17006` stays separate from `K17005` because `Expr::Call` carries no callee `ExprId` for a bare implicit-invoke call (`g`), so stability is checked in `flow::check_unsafe_implicit_invoke` rather than `resolve::local_smartcast`. Consider folding `K17006` into `K17005` if `Expr::Call` gains a callee `ExprId` for bare calls.
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/flow.rs`); anchored on the call expression.
- **Message template**: `"Smart cast to '{0}' is impossible for the implicit 'invoke' receiver '{1}' because it is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then call that."`
- **Counterpart**: `kotlinc["SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"]` in `kind.rs`.

## Failure paths

- Every member-property code (`K17001`–`K17004`, `K17007`) and `K17005` returns the narrowed type best effort alongside reporting, so one unstable smart cast does not cascade into unrelated downstream type errors.
- Unresolved property owners, non-property members, and bindings without an active narrowing that changes their type produce no diagnostic. A negative type fact alone leaves the type unchanged.
