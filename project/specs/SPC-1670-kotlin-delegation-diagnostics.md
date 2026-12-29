---
id: SPC-1670
artifact: spec
status: live
revised: 2026-12-29
states:
  [REQ-6351, REQ-6352, REQ-6353, REQ-6354, REQ-6355, REQ-6356, REQ-6357]
---

# Kotlin delegation diagnostics (K16)

## Status

| Metric            | Value                                                                                                                                                                      |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `16` (`delegation`, compiler rule)                                                                                                                                         |
| Implemented codes | `17` (`K16001`–`K16017`; severity: `17` errors, `0` warnings)                                                                                                              |
| Counterparts      | `17` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                          |
| Gold fixtures     | `48`; a code fires in `K16001`: 3, `K16002`: 3, `K16003`: 1, `K16004`: 2, `K16005`: 1, `K16006`: 7, `K16007`: 9, `K16014`: 3, `K16015`: 3, `K16016`: 2, the others: 1 each |
| Emitting crates   | `vlie-analysis` (`semantic/kotlin/inheritance.rs`, `semantic/kotlin/delegation.rs`), `vlie-infer` (`walk/flow.rs` via `walk/delegate.rs`)                                  |

## Scope

Theme `16` covers Kotlin `by` delegation: class interface delegation
(`class B : I by d`) and delegated properties (`val x by lazy { ... }`),
including the `getValue`, `setValue`, and `provideDelegate` operator
contract. It defines seventeen implemented error codes (`K16001` through
`K16017`).

## Boundary

- `K16001`, `K16002`, and `K16005` run in semantic analysis inside
  `KotlinSupertypeListCheck`
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`), sharing
  one supertype-list traversal with `K13002` and `K13013`–`K13018`.
  `K16002` and `K16005` are pure CST checks; `K16001` resolves the
  delegated supertype. Colocating these class-delegation checks in
  `KotlinSupertypeListCheck` ensures a delegated class reports one
  delegation error rather than a duplicate final-class supertype error
  (`K13016`), at the trade-off of keeping theme-16 class-delegation
  checks in theme 13's source file.
- `K16003` and `K16008`–`K16013` (the facets of an invalid
  delegated-property declaration) and `K16004` run in semantic analysis
  (`KotlinDelegatedPropertyDeclarationCheck` and
  `KotlinDelegateAnnotationTargetCheck` in
  `crates/vlie-analysis/src/semantic/kotlin/delegation.rs`) as pure CST
  and modifier checks covering class-level, top-level, and local
  delegated properties alike.
- `K16006`, `K16014` and `K16015` (the local operator-contract faults)
  and `K16007`, `K16016` and `K16017` (the member ones) are by-products
  of the body walk in `vlie-infer`. A delegated property is a
  `Stmt::Let` with a delegate, of a function body or of a class's
  initialization, and `post_let` (`crates/vlie-infer/src/walk/flow.rs`)
  checks each with
  `crates/vlie-infer/src/walk/delegate.rs::check_delegate_contract`:
  `K16007` for a property of a class at any depth and `K16006` for any
  other.
- **Arity-only sound-subset rationale and trade-off:**
  `check_delegate_contract` matches `getValue`, `setValue`, and
  `provideDelegate` by name and arity only because a missing-name or
  wrong-arity candidate is invalid regardless of parameter types,
  mirroring the declaration-shape subset rules `K18001`–`K18003` without
  requiring full overload resolution. The trade-off is under-reporting:
  a `getValue` or `setValue` with matching arity but incompatible
  parameter types passes silently. The result of `getValue` is compared
  with the written property type only where neither the delegate nor
  either type has type arguments left to infer. The result of `setValue`
  is free.
- **Extension operators:** the receiver's own and inherited methods come
  first, then the extension functions of the nearest scope that has one
  whose receiver type takes the delegate, a local function included
  (`lookup_operator`). A library property's accessor is no candidate,
  though the getter of `Lazy.value` compiles to `getValue`. `K06015`
  ConventionCallAmbiguity needs two methods that different types
  declare, or two extensions of one scope of which neither has the more
  specific receiver.
- A destructuring declaration using `by` delegation reports `K02025`
  InitializerRequiredForDestructuringDeclaration (theme `02`) and is
  skipped by `K16003` and `K16004`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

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

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause whose
  supertype resolves to `DeclKind::Class` or `DeclKind::ValueClass`.
  Checked before the supertype-kind branches in
  `KotlinSupertypeListCheck` so a delegated class produces one
  delegation error rather than a final-class supertype error; an
  unresolved delegate type is skipped, and an `object`, `enum`, or
  `annotation class` target falls through to `K13002`. (REQ-6351)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored
  on the supertype node.
- **Message template**:
  `"Only an interface can be delegated to with 'by'. '{0}' is a class — delegate to an interface it implements, or drop the 'by' clause."`
- **Counterpart**: `kotlinc["DELEGATION_NOT_TO_INTERFACE"]` in
  `kind.rs`.

### K16002 DelegationInInterface

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in an
  `interface` (or `fun interface`) supertype list, decided purely from
  the CST with no type resolution. (REQ-6352)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored
  on the supertype node.
- **Message template**:
  `"An interface cannot use 'by' delegation. Remove the 'by' clause delegating to '{0}'."`
- **Counterpart**: `kotlinc["DELEGATION_IN_INTERFACE"]` in `kind.rs`.

### K16003 DelegatedPropertyInInterface

- **Trigger**: A delegated property is declared in an interface
  (`DELEGATED_PROPERTY_IN_INTERFACE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is declared in an interface, which cannot hold a delegated property. Remove the 'by' clause, or declare the property in a class."`
- **Counterpart**: `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE"]` in
  `kind.rs`.

### K16008 AbstractDelegatedProperty

- **Trigger**: An `abstract` property has a delegate
  (`ABSTRACT_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is abstract, so it cannot be delegated. Remove 'abstract' or the 'by' clause."`
- **Counterpart**: `kotlinc["ABSTRACT_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16009 ExpectedDelegatedProperty

- **Trigger**: An `expect` property has a delegate
  (`EXPECTED_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is expected, so it cannot be delegated. Remove 'expect' or the 'by' clause."`
- **Counterpart**: `kotlinc["EXPECTED_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16010 AccessorForDelegatedProperty

- **Trigger**: A delegated property declares an accessor with a body
  (`ACCESSOR_FOR_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Delegated property '{0}' cannot declare an accessor with a body, because the delegate supplies it. Remove the accessor body."`
- **Counterpart**: `kotlinc["ACCESSOR_FOR_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16011 ConstDelegatedProperty

- **Trigger**: A `const` property has a delegate
  (`CONST_VAL_WITH_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is 'const', so it cannot be delegated. Remove 'const' or the 'by' clause."`
- **Counterpart**: `kotlinc["CONST_VAL_WITH_DELEGATE"]` in `kind.rs`.

### K16012 VolatileDelegatedProperty

- **Trigger**: A delegated property is marked `@Volatile`
  (`VOLATILE_ON_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Delegated property '{0}' cannot be marked '@Volatile', because it has no backing field. Remove '@Volatile'."`
- **Counterpart**: `kotlinc["VOLATILE_ON_DELEGATE"]` in `kind.rs`.

### K16013 UnnamedDelegatedProperty

- **Trigger**: A delegated property is unnamed
  (`UNNAMED_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"A delegated property cannot be named '_'. Give it a name."`
- **Counterpart**: `kotlinc["UNNAMED_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16004 DelegateAnnotationTargetHasNoDelegate

- **Trigger**: `KotlinDelegateAnnotationTargetCheck` finds, on a named
  `KT_PROPERTY_DECL` with no `KT_PROPERTY_DELEGATE` child, a
  `KT_ANNOTATION` whose use-site target token before `:` is `delegate`;
  the annotation need not resolve. (REQ-6354)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/delegation.rs`); anchored
  on the offending `KT_ANNOTATION` node.
- **Message template**:
  `"'@delegate:' annotations can only be applied to a delegated property. Property '{0}' has no 'by' clause."`
- **Counterpart**:
  `kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"]` in
  `kind.rs`.

### K16005 DelegationInExpectClass

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in a
  `KT_CLASS_DECL` whose modifier list carries `expect`, decided purely
  from the CST with no type resolution. (REQ-6355)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`); anchored
  on the supertype node.
- **Message template**:
  `"An 'expect class' cannot implement a supertype by delegation. Remove the 'by' clause delegating to '{0}'."`
- **Counterpart**:
  `kotlinc["IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS"]` in
  `kind.rs`.

### K16006 DelegateOperatorMissing

- **Trigger**: The delegate of a local or top-level property lacks a
  `getValue` or `setValue` convention function
  (`DELEGATE_SPECIAL_FUNCTION_MISSING`). A compiled top-level extension
  of the same name counts only when its receiver accepts the delegate's
  type, so the standard library's `Lazy` and `Map` accessors don't hide
  the missing function. `K16007` is the class-level counterpart.
  `check_delegate_contract` runs where the delegate has a resolved class
  type (`REQ-6356`):
- `provideDelegate` (arity `2`) is looked up first among the methods of
  the receiver and then among the extensions in scope that take it. The
  result type of an applicable one is the receiver of `getValue` and
  `setValue`; when it is unknown, nothing is reported.
- `getValue` (arity `2`) is required, and `setValue` (arity `3`) too for
  a `var`.
- Candidate matching checks arity only (`params == required_arity` or
  trailing `vararg`), reading arity from source item trees. Candidates
  that tie report `K06015` instead.
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"The delegate of this property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]` in
  `kind.rs`.

### K16014 DelegateOperatorNoneApplicable

- **Trigger**: The delegate of a local or top-level property has a
  `getValue` or `setValue` that no call fits
  (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`), or the nearest scope
  with extensions of the name has several that source declares, none for
  the delegate's type, or the delegate can be null and an extension of
  the name takes only its non-null value, by the receiver type it
  declares or by the bound of its type parameter (`REQ-6356`).
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"No '{0}' function of the delegate of this property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16015 DelegateOperatorReturnTypeMismatch

- **Trigger**: The `getValue` of a local or top-level delegated property
  returns a type that isn't a subtype of the property's written type
  (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6356`).
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"The 'getValue' function of the delegate of this property returns '{0}', but the property's type is '{1}'. Change one of the two types."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in
  `kind.rs`.

### K16007 DelegatedPropertyMemberOperatorMissing

- **Trigger**: A class-level delegated property's delegate lacks a
  `getValue` or `setValue` convention function
  (`DELEGATE_SPECIAL_FUNCTION_MISSING`): the check of `K16006`, for a
  delegated property that a class or object declares, at any depth and
  in a class declared in a body too. The delegate is typed as part of
  the class's initialization body (`function_body` at
  `FunctionLoc::class_init`), where the primary constructor's parameters
  and the earlier properties are in scope with their types (`REQ-6357`).
  A lambda whose result is a generic call, as in
  `by lazy { columns to source }`, gives the delegate its inferred type
  arguments.
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"The delegate of this class-level property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]` in
  `kind.rs`.

### K16016 DelegatedPropertyMemberOperatorNoneApplicable

- **Trigger**: A class-level delegated property's delegate has a
  `getValue` or `setValue` that no call fits
  (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`), under the conditions of
  `K16014` (`REQ-6357`). A generic delegate, and a generic member
  extension `getValue` or `setValue`, are compared with the type
  arguments that the delegate expression infers.
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"No '{0}' function of the delegate of this class-level property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16017 DelegatedPropertyMemberOperatorReturnTypeMismatch

- **Trigger**: A class-level delegated property's `getValue` returns a
  type that isn't a subtype of the property's written type
  (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6357`).
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/flow.rs`, via
  `crates/vlie-infer/src/walk/delegate.rs`); anchored on the delegate
  expression.
- **Message template**:
  `"The 'getValue' function of the delegate of this class-level property returns '{0}', but the property's type is '{1}'. Change one of the two types."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in
  `kind.rs`.

### Conditions

Each condition that a fixture names for the class-level operator codes.

| Code     | Condition                  | What the fixture shows                                                                        |
| -------- | -------------------------- | --------------------------------------------------------------------------------------------- |
| `K16007` | `incomplete-lambda-result` | near miss: `by lazy` over a lambda whose result is an infix generic call                      |
| `K16016` | `generic-delegate`         | near miss: a delegate that a generic lambda gives, read and written through member extensions |

## Failure paths

- `K16001`: the supertype-list check continues past the invalid
  delegation target without emitting a duplicate `K13016` final-class
  error; the class declaration remains registered.
- `K16002` and `K16005`: the `by` specifier is rejected early in
  `KotlinSupertypeListCheck` without running further supertype-kind
  checks on that specifier.
- `K16003`: every applicable declaration-shape facet is reported
  independently so one violation does not mask another.
- `K16004`: the invalid `@delegate:` target is reported on the
  annotation while the property declaration remains intact.
- `K16006`: when `getValue` resolves, the local binding takes its
  declared type if present, or `getValue`'s return type; when `getValue`
  cannot resolve, the local binding falls back to its declared type if
  present, or `TypeKind::Error`.
- `K16007`: an unresolved delegate expression stays silent rather than
  guessing, and each member property's delegate expression is typed in
  isolation so one broken delegate does not poison sibling members.
