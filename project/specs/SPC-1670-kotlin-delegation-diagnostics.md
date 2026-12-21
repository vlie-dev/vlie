---
id: SPC-1670
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-6351, REQ-6352, REQ-6353, REQ-6354, REQ-6355, REQ-6356, REQ-6357]
---

# Kotlin delegation diagnostics (K16)

## Status

| Metric            | Value                                                                                                                                                                |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `16` (`delegation`, compiler rule)                                                                                                                                   |
| Implemented codes | `7` (`K16001`–`K16007`; severity: `7` errors, `0` warnings)                                                                                                          |
| Counterparts      | `7` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                     |
| Gold fixtures     | `29` (`K16001`: 3, `K16002`: 3, `K16003`: 7, `K16004`: 2, `K16005`: 1, `K16006`: 4, `K16007`: 9)                                                                     |
| Emitting crates   | `vlie-analysis` (`semantic/kotlin/inheritance.rs`, `semantic/kotlin/delegation.rs`), `vlie-infer` (`walk/flow.rs`, `walk/member_delegate.rs` via `walk/delegate.rs`) |

## Scope

Theme `16` covers Kotlin `by` delegation: class interface delegation (`class B : I by d`) and delegated properties (`val x by lazy { ... }`), including the `getValue`, `setValue`, and `provideDelegate` operator contract. It defines seven implemented error codes (`K16001` through `K16007`).

## Boundary

- `K16001`, `K16002`, and `K16005` run in semantic analysis inside `KotlinSupertypeListCheck` (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`), sharing one supertype-list traversal with `K13002`. `K16002` and `K16005` are pure CST checks; `K16001` resolves the delegated supertype. Colocating these class-delegation checks in `KotlinSupertypeListCheck` ensures a delegated class reports one delegation error rather than a duplicate final-class supertype error (`K13002`), at the trade-off of keeping theme-16 class-delegation checks in theme 13's source file.
- `K16003` and `K16004` run in semantic analysis (`KotlinDelegatedPropertyDeclarationCheck` and `KotlinDelegateAnnotationTargetCheck` in `crates/vlie-analysis/src/semantic/kotlin/delegation.rs`) as pure CST and modifier checks covering class-level, top-level, and local delegated properties alike.
- `K16006` and `K16007` are model by-products of `vlie-infer`, sharing `crates/vlie-infer/src/walk/delegate.rs::check_delegate_contract`: `K16006` runs during the function-body walk (`crates/vlie-infer/src/walk/flow.rs`) for local delegated properties, and `K16007` runs in `crates/vlie-infer/src/walk/member_delegate.rs` for member delegated properties of top-level classes.
- **Arity-only sound-subset rationale and trade-off:** `check_delegate_contract` matches `getValue`, `setValue`, and `provideDelegate` by name and arity only because a missing-name or wrong-arity candidate is invalid regardless of parameter types, mirroring the declaration-shape subset rules `K18001`–`K18003` without requiring full overload resolution. The trade-off is under-reporting: a `getValue` or `setValue` with matching arity but incompatible parameter types—or a `getValue` with an incompatible return type—passes silently (only `setValue`'s return type is checked against `kotlin.Unit`).
- **Extension-fallback ambiguity invariant:** `K06015` ConventionCallAmbiguity applies only over the receiver's own member closure (`members_over_type_closure`); the scope-based fallback (`resolve_name_in_body`) keeps first-applicable-wins because it does not verify extension-receiver compatibility.
- A destructuring declaration using `by` delegation reports `K02025` InitializerRequiredForDestructuringDeclaration (theme `02`) and is skipped by `K16003` and `K16004`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no lint category, and `Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                                    | Level | Lint | Counterpart (`kind.rs`)                                                                                                                                                                                                        | Stage             |
| -------- | ------------------------------------------ | ----- | ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------- |
| `K16001` | `KDelegationNotToInterface`                | Error | none | `kotlinc["DELEGATION_NOT_TO_INTERFACE"]`                                                                                                                                                                                       | semantic analysis |
| `K16002` | `KDelegationInInterface`                   | Error | none | `kotlinc["DELEGATION_IN_INTERFACE"]`                                                                                                                                                                                           | semantic analysis |
| `K16003` | `KDelegatedPropertyDeclarationError`       | Error | none | `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE", "ABSTRACT_DELEGATED_PROPERTY", "EXPECTED_DELEGATED_PROPERTY", "ACCESSOR_FOR_DELEGATED_PROPERTY", "CONST_VAL_WITH_DELEGATE", "VOLATILE_ON_DELEGATE", "UNNAMED_DELEGATED_PROPERTY"]` | semantic analysis |
| `K16004` | `KDelegateAnnotationTargetHasNoDelegate`   | Error | none | `kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"]`                                                                                                                                                                      | semantic analysis |
| `K16005` | `KDelegationInExpectClass`                 | Error | none | `kotlinc["IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS"]`                                                                                                                                                                      | semantic analysis |
| `K16006` | `KDelegateOperatorContractError`           | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING", "DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE", "DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]`                                                                                  | type inference    |
| `K16007` | `KDelegatedPropertyMemberOperatorContract` | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING", "DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE", "DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]`                                                                                  | type inference    |

### K16001 DelegationNotToInterface

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause whose supertype resolves to `DeclKind::Class` or `DeclKind::ValueClass`. Checked before the supertype-kind branches in `KotlinSupertypeListCheck` so a delegated class produces one delegation error rather than a final-class supertype error; an unresolved delegate type is skipped, and an `object`, `enum`, or `annotation class` target falls through to `K13002`. (REQ-6351)
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored on the supertype node.
- **Message template**: `"Only an interface can be delegated to with 'by'. '{0}' is a class — delegate to an interface it implements, or drop the 'by' clause."`
- **Counterpart**: `kotlinc["DELEGATION_NOT_TO_INTERFACE"]` in `kind.rs`.

### K16002 DelegationInInterface

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in an `interface` (or `fun interface`) supertype list, decided purely from the CST with no type resolution. (REQ-6352)
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored on the supertype node.
- **Message template**: `"An interface cannot use 'by' delegation. Remove the 'by' clause delegating to '{0}'."`
- **Counterpart**: `kotlinc["DELEGATION_IN_INTERFACE"]` in `kind.rs`.

### K16003 DelegatedPropertyDeclarationError

- **Trigger**: `KotlinDelegatedPropertyDeclarationCheck` inspects every named `KT_PROPERTY_DECL` carrying a `KT_PROPERTY_DELEGATE` child (skipping destructuring declarations, which have no `KT_NAME`) and reports once for every applicable facet:
- declared directly in an `interface` or `fun interface`;
- carries the `abstract` modifier;
- carries the `expect` modifier or is declared directly in an `expect` class;
- declares a `get` or `set` accessor with a block (`{ ... }`) or expression (`= ...`) body (a bodiless accessor does not trigger);
- carries the `const` modifier;
- carries an annotation whose simple name is `Volatile`;
- is named `_`. (REQ-6353)
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Delegated property '{0}': {1}."`
- **Counterpart**: `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE", "ABSTRACT_DELEGATED_PROPERTY", "EXPECTED_DELEGATED_PROPERTY", "ACCESSOR_FOR_DELEGATED_PROPERTY", "CONST_VAL_WITH_DELEGATE", "VOLATILE_ON_DELEGATE", "UNNAMED_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16004 DelegateAnnotationTargetHasNoDelegate

- **Trigger**: `KotlinDelegateAnnotationTargetCheck` finds, on a named `KT_PROPERTY_DECL` with no `KT_PROPERTY_DELEGATE` child, a `KT_ANNOTATION` whose use-site target token before `:` is `delegate`; the annotation need not resolve. (REQ-6354)
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the offending `KT_ANNOTATION` node.
- **Message template**: `"'@delegate:' annotations can only be applied to a delegated property. Property '{0}' has no 'by' clause."`
- **Counterpart**: `kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"]` in `kind.rs`.

### K16005 DelegationInExpectClass

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in a `KT_CLASS_DECL` whose modifier list carries `expect`, decided purely from the CST with no type resolution. (REQ-6355)
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored on the supertype node.
- **Message template**: `"An 'expect class' cannot implement a supertype by delegation. Remove the 'by' clause delegating to '{0}'."`
- **Counterpart**: `kotlinc["IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS"]` in `kind.rs`.

### K16006 DelegateOperatorContractError

- **Trigger**: for a local delegated property (`Stmt::Let` with `delegate: Some(expr)`), the body walk in `crates/vlie-infer/src/walk/flow.rs` types `expr` and calls `check_delegate_contract`. When `expr` resolves to a concrete `TypeKind::Applied` receiver type:
- `provideDelegate` (arity `2`) is looked up first across the receiver's member closure (`members_over_type_closure`), falling back to scope-based resolution (`resolve_name_in_body`) for in-scope extensions; an applicable candidate's resolved return type redirects `getValue` and `setValue` lookup to that type.
- `getValue` (arity `2`) is required; missing or inapplicable candidates emit `K16006`.
- For a `var` (`is_mutable`), `setValue` (arity `3`) is also required and its resolved return type must be `kotlin.Unit`.
- Candidate matching checks arity only (`params == required_arity` or trailing `vararg`), reading arity from source item trees; an unresolved delegate type is skipped. Two or more arity-applicable candidates in the receiver's own member closure report `K06015` instead of `K16006`. (REQ-6356)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/flow.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"Delegate operator '{0}' on this property: {1}."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING", "DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE", "DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in `kind.rs`.

### K16007 DelegatedPropertyMemberOperatorContract

- **Trigger**: `member_delegate_diagnostics` (`crates/vlie-infer/src/walk/member_delegate.rs`) runs the same `check_delegate_contract` validation on every `Stmt::Let` with `delegate: Some(expr)` in the class's initialization body (`function_body` at `FunctionLoc::class_init`) for each top-level `Item::Class` in a Kotlin or Kotlin script file. Primary-constructor parameters are bound to fresh unconstrained inference variables, and only each delegate subexpression is typed via `infer_expr`. Delegates in nested classes are not enumerated, and a delegate expression referencing an earlier sibling property resolves that reference as unknown and is skipped. Ordinary inference diagnostics inside the delegate subexpression still surface. (REQ-6357)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/member_delegate.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"Delegate operator '{0}' on this class-level property: {1}."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING", "DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE", "DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in `kind.rs` (member-property case).

## Failure paths

- `K16001`: the supertype-list check continues past the invalid delegation target without emitting a duplicate `K13002` final-class error; the class declaration remains registered.
- `K16002` and `K16005`: the `by` specifier is rejected early in `KotlinSupertypeListCheck` without running further supertype-kind checks on that specifier.
- `K16003`: every applicable declaration-shape facet is reported independently so one violation does not mask another.
- `K16004`: the invalid `@delegate:` target is reported on the annotation while the property declaration remains intact.
- `K16006`: when `getValue` resolves, the local binding takes `getValue`'s return type reconciled with any declared type; when `getValue` cannot resolve, the local binding falls back to its declared type if present, or `TypeKind::Error`.
- `K16007`: an unresolved delegate expression stays silent rather than guessing, and each member property's delegate expression is typed in isolation so one broken delegate does not poison sibling members.
