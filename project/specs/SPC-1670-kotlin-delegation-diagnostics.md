---
id: SPC-1670
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-6351, REQ-6352, REQ-6353, REQ-6354, REQ-6355, REQ-6356, REQ-6357]
---

# Kotlin delegation diagnostics (K16)

## Status

| Metric            | Value                                                                                                                                                                |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `16` (`delegation`, compiler rule)                                                                                                                                   |
| Implemented codes | `17` (`K16001`–`K16017`; severity: `17` errors, `0` warnings)                                                                                                        |
| Counterparts      | `17` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                    |
| Gold fixtures     | `34` (`K16001`: 3, `K16002`: 3, `K16003`: 1, `K16004`: 2, `K16005`: 1, `K16006`: 3, `K16007`: 8, `K16014`: 2, `K16015`: 3, the others: 1 each)                       |
| Emitting crates   | `vlie-analysis` (`semantic/kotlin/inheritance.rs`, `semantic/kotlin/delegation.rs`), `vlie-infer` (`walk/flow.rs`, `walk/member_delegate.rs` via `walk/delegate.rs`) |

## Scope

Theme `16` covers Kotlin `by` delegation: class interface delegation (`class B : I by d`) and delegated properties (`val x by lazy { ... }`), including the `getValue`, `setValue`, and `provideDelegate` operator contract. It defines seventeen implemented error codes (`K16001` through `K16017`).

## Boundary

- `K16001`, `K16002`, and `K16005` run in semantic analysis inside `KotlinSupertypeListCheck` (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`), sharing one supertype-list traversal with `K13002` and `K13013`–`K13018`. `K16002` and `K16005` are pure CST checks; `K16001` resolves the delegated supertype. Colocating these class-delegation checks in `KotlinSupertypeListCheck` ensures a delegated class reports one delegation error rather than a duplicate final-class supertype error (`K13016`), at the trade-off of keeping theme-16 class-delegation checks in theme 13's source file.
- `K16003` and `K16008`–`K16013` (the facets of an invalid delegated-property declaration) and `K16004` run in semantic analysis (`KotlinDelegatedPropertyDeclarationCheck` and `KotlinDelegateAnnotationTargetCheck` in `crates/vlie-analysis/src/semantic/kotlin/delegation.rs`) as pure CST and modifier checks covering class-level, top-level, and local delegated properties alike.
- `K16006`, `K16014` and `K16015` (the local operator-contract faults) and `K16007`, `K16016` and `K16017` (the member ones) are model by-products of `vlie-infer`, sharing `crates/vlie-infer/src/walk/delegate.rs::check_delegate_contract`: `K16006` runs during the function-body walk (`crates/vlie-infer/src/walk/flow.rs`) for local delegated properties, and `K16007` runs in `crates/vlie-infer/src/walk/member_delegate.rs` for member delegated properties of top-level classes.
- **Arity-only sound-subset rationale and trade-off:** `check_delegate_contract` matches `getValue`, `setValue`, and `provideDelegate` by name and arity only because a missing-name or wrong-arity candidate is invalid regardless of parameter types, mirroring the declaration-shape subset rules `K18001`–`K18003` without requiring full overload resolution. The trade-off is under-reporting: a `getValue` or `setValue` with matching arity but incompatible parameter types passes silently, and so does a member property's `getValue` with an incompatible return type.
- **Extension-fallback ambiguity invariant:** `K06015` ConventionCallAmbiguity applies only over the receiver's own member closure (`members_over_type_closure`); an extension is a candidate only when its receiver accepts the delegate's type. The nearest scope that has one decides, the most specific receiver wins there, and the result is unknown when none is.
- A destructuring declaration using `by` delegation reports `K02025` InitializerRequiredForDestructuringDeclaration (theme `02`) and is skipped by `K16003` and `K16004`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no lint category, and `Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                                              | Level | Lint | Counterpart (`kind.rs`)                                     | Stage             |
| -------- | ---------------------------------------------------- | ----- | ---- | ----------------------------------------------------------- | ----------------- |
| `K16001` | `KDelegationNotToInterface`                          | Error | none | `kotlinc["DELEGATION_NOT_TO_INTERFACE"]`                    | semantic analysis |
| `K16002` | `KDelegationInInterface`                             | Error | none | `kotlinc["DELEGATION_IN_INTERFACE"]`                        | semantic analysis |
| `K16003` | `KDelegatedPropertyInInterface`                      | Error | none | `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE"]`                | semantic analysis |
| `K16008` | `KAbstractDelegatedProperty`                         | Error | none | `kotlinc["ABSTRACT_DELEGATED_PROPERTY"]`                    | semantic analysis |
| `K16009` | `KExpectedDelegatedProperty`                         | Error | none | `kotlinc["EXPECTED_DELEGATED_PROPERTY"]`                    | semantic analysis |
| `K16010` | `KAccessorForDelegatedProperty`                      | Error | none | `kotlinc["ACCESSOR_FOR_DELEGATED_PROPERTY"]`                | semantic analysis |
| `K16011` | `KConstDelegatedProperty`                            | Error | none | `kotlinc["CONST_VAL_WITH_DELEGATE"]`                        | semantic analysis |
| `K16012` | `KVolatileDelegatedProperty`                         | Error | none | `kotlinc["VOLATILE_ON_DELEGATE"]`                           | semantic analysis |
| `K16013` | `KUnnamedDelegatedProperty`                          | Error | none | `kotlinc["UNNAMED_DELEGATED_PROPERTY"]`                     | semantic analysis |
| `K16004` | `KDelegateAnnotationTargetHasNoDelegate`             | Error | none | `kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"]`   | semantic analysis |
| `K16005` | `KDelegationInExpectClass`                           | Error | none | `kotlinc["IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS"]`   | semantic analysis |
| `K16006` | `KDelegateOperatorMissing`                           | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]`              | type inference    |
| `K16014` | `KDelegateOperatorNoneApplicable`                    | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]`      | type inference    |
| `K16015` | `KDelegateOperatorReturnTypeMismatch`                | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` | type inference    |
| `K16007` | `KDelegatedPropertyMemberOperatorMissing`            | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]`              | type inference    |
| `K16016` | `KDelegatedPropertyMemberOperatorNoneApplicable`     | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]`      | type inference    |
| `K16017` | `KDelegatedPropertyMemberOperatorReturnTypeMismatch` | Error | none | `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` | type inference    |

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

### K16003 DelegatedPropertyInInterface

- **Trigger**: A delegated property is declared in an interface (`DELEGATED_PROPERTY_IN_INTERFACE`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Property '{0}' is declared in an interface, which cannot hold a delegated property. Remove the 'by' clause, or declare the property in a class."`
- **Counterpart**: `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE"]` in `kind.rs`.

### K16008 AbstractDelegatedProperty

- **Trigger**: An `abstract` property has a delegate (`ABSTRACT_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Property '{0}' is abstract, so it cannot be delegated. Remove 'abstract' or the 'by' clause."`
- **Counterpart**: `kotlinc["ABSTRACT_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16009 ExpectedDelegatedProperty

- **Trigger**: An `expect` property has a delegate (`EXPECTED_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Property '{0}' is expected, so it cannot be delegated. Remove 'expect' or the 'by' clause."`
- **Counterpart**: `kotlinc["EXPECTED_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16010 AccessorForDelegatedProperty

- **Trigger**: A delegated property declares an accessor with a body (`ACCESSOR_FOR_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Delegated property '{0}' cannot declare an accessor with a body, because the delegate supplies it. Remove the accessor body."`
- **Counterpart**: `kotlinc["ACCESSOR_FOR_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16011 ConstDelegatedProperty

- **Trigger**: A `const` property has a delegate (`CONST_VAL_WITH_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Property '{0}' is 'const', so it cannot be delegated. Remove 'const' or the 'by' clause."`
- **Counterpart**: `kotlinc["CONST_VAL_WITH_DELEGATE"]` in `kind.rs`.

### K16012 VolatileDelegatedProperty

- **Trigger**: A delegated property is marked `@Volatile` (`VOLATILE_ON_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"Delegated property '{0}' cannot be marked '@Volatile', because it has no backing field. Remove '@Volatile'."`
- **Counterpart**: `kotlinc["VOLATILE_ON_DELEGATE"]` in `kind.rs`.

### K16013 UnnamedDelegatedProperty

- **Trigger**: A delegated property is unnamed (`UNNAMED_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**: `"A delegated property cannot be named '_'. Give it a name."`
- **Counterpart**: `kotlinc["UNNAMED_DELEGATED_PROPERTY"]` in `kind.rs`.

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

### K16006 DelegateOperatorMissing

- **Trigger**: for a local delegated property (`Stmt::Let` with `delegate: Some(expr)`), the body walk in `crates/vlie-infer/src/walk/flow.rs` types `expr` and calls `check_delegate_contract`. When `expr` resolves to a concrete `TypeKind::Applied` receiver type:
- `provideDelegate` (arity `2`) is looked up first across the receiver's member closure (`members_over_type_closure`), falling back to the extensions in scope whose receiver accepts the delegate's type. An applicable candidate's return type redirects the `getValue` and `setValue` lookup to that type, and when that type is unknown nothing is checked or reported.
- `getValue` (arity `2`) is required; a missing one emits `K16006`, and one with no applicable candidate `K16014`. An extension of another type is no candidate, so the standard library's `Lazy` and `Map` accessors don't hide a missing function. When the nearest scope has several source extensions of the name and none accepts the delegate's type, `K16014` reports, as kotlinc does. A member's return type takes the type arguments of the delegate's type. When the local has a declared type that can't hold it, `check_get_value_result` emits `K16015`. A type that is unknown, still names a type variable, or belongs to a generic class isn't compared.
- For a `var` (`is_mutable`), `setValue` (arity `3`) is also required and its resolved return type must be `kotlin.Unit`, or `K16015` reports.
- Candidate matching checks arity only (`params == required_arity` or trailing `vararg`), reading arity from source item trees and class files; an unresolved delegate type is skipped. A library property's accessor is no candidate, though the getter of `Lazy.value` compiles to `getValue`, and an extension is one only of a type its receiver accepts. An operator's return type that names a type variable no receiver solves is unknown. Two or more arity-applicable candidates in the receiver's own member closure, none of whose classes inherits from another's, report `K06015` instead; with a library member among them the result is unknown. (REQ-6356)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/flow.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"The delegate of this local property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]` in `kind.rs`.

### K16014 DelegateOperatorNoneApplicable

- **Trigger**: A local delegated property's delegate has a `getValue` or `setValue` that no call fits (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`) (`REQ-6356`).
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/flow.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"No '{0}' function of the delegate of this local property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16015 DelegateOperatorReturnTypeMismatch

- **Trigger**: A local delegated property's `getValue` returns a type its declared type can't hold, or its `setValue` returns a type other than `Unit` (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6356`).
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/flow.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"The '{0}' function of the delegate of this local property returns '{1}', but it must return '{2}'. Change its return type to '{2}'."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in `kind.rs`.

### K16007 DelegatedPropertyMemberOperatorMissing

- **Trigger**: A class-level delegated property's delegate lacks a `getValue` or `setValue` convention function (`DELEGATE_SPECIAL_FUNCTION_MISSING`): the member-property generalization of `K16006`. Model by-product of inference over the delegate expression scoped from the class's constructor-init body (`REQ-6357`).
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/member_delegate.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"The delegate of this class-level property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]` in `kind.rs`.

### K16016 DelegatedPropertyMemberOperatorNoneApplicable

- **Trigger**: A class-level delegated property's delegate has a `getValue` or `setValue` that no call fits (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`) (`REQ-6357`).
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/member_delegate.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"No '{0}' function of the delegate of this class-level property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16017 DelegatedPropertyMemberOperatorReturnTypeMismatch

- **Trigger**: A class-level delegated property's `setValue` returns a type other than `Unit` (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6357`).
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/member_delegate.rs`, via `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate expression.
- **Message template**: `"The '{0}' function of the delegate of this class-level property returns '{1}', but it must return '{2}'. Change its return type to '{2}'."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in `kind.rs`.

## Failure paths

- `K16001`: the supertype-list check continues past the invalid delegation target without emitting a duplicate `K13016` final-class error; the class declaration remains registered.
- `K16002` and `K16005`: the `by` specifier is rejected early in `KotlinSupertypeListCheck` without running further supertype-kind checks on that specifier.
- `K16003`: every applicable declaration-shape facet is reported independently so one violation does not mask another.
- `K16004`: the invalid `@delegate:` target is reported on the annotation while the property declaration remains intact.
- `K16006`: when `getValue` resolves, the local binding takes its declared type if present, or `getValue`'s return type; when `getValue` cannot resolve, the local binding falls back to its declared type if present, or `TypeKind::Error`.
- `K16007`: an unresolved delegate expression stays silent rather than guessing, and each member property's delegate expression is typed in isolation so one broken delegate does not poison sibling members.
