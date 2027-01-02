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

| Metric            | Value                                                                                                                                                                                                                         |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `16` (`delegation`, compiler rule)                                                                                                                                                                                            |
| Implemented codes | `17` (`K16001`–`K16017`; severity: `17` errors, `0` warnings)                                                                                                                                                                 |
| Counterparts      | `17` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                                                                             |
| Gold fixtures     | 86                                                                                                                                                                                                                            |
| Emitting crates   | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`), `vlie-analysis-declarations-kotlin` (`semantic/delegation.rs`), `vlie-inference-expressions` (`statement_attribution.rs`, `delegate_contract_attribution.rs`) |

## Scope

Theme `16` covers Kotlin `by` delegation: class interface delegation
(`class B : I by d`) and delegated properties (`val x by lazy { ... }`),
including the `getValue`, `setValue`, and `provideDelegate` operator
contract. It defines seventeen implemented error codes (`K16001` through
`K16017`).

## Boundary

- `K16001`, `K16002`, and `K16005` run in semantic analysis inside
  `KotlinSupertypeListCheck`
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance.rs`),
  sharing one supertype-list traversal with `K13002` and
  `K13013`–`K13018`. `K16002` and `K16005` are pure CST checks; `K16001`
  resolves the delegated supertype and is reported beside the other
  faults of that supertype, such as a final class (`K13016`) or an
  object (`K13014`).
- `K16003` and `K16008`–`K16013` (the facets of an invalid
  delegated-property declaration) and `K16004` run in semantic analysis
  (`KotlinDelegatedPropertyDeclarationCheck` and
  `KotlinDelegateAnnotationTargetCheck` in
  `crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`),
  CST and modifier checks of class-level, top-level, and local delegated
  properties. `K16004` and `K16012` resolve each annotation at its entry
  in the syntax tree. `K16008` and `K16011` own the abstract and const
  delegate conditions, while `K02015` and `K02013` cover non-delegated
  properties (SPC-1530).
- `K16006`, `K16014` and `K16015` (the local operator-contract faults)
  and `K16007`, `K16016` and `K16017` (the member ones) are by-products
  of the body walk in `vlie-inference-bodies`. A delegated property is a
  `Stmt::Let` with a delegate, of a function body or of a class's
  initialization, and `post_let`
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`)
  checks each with
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs::check_delegate_contract`:
  `K16007` for a property of a class at any depth and `K16006` for any
  other.
- **Arity-only sound-subset rationale and trade-off:**
  `check_delegate_contract` matches `getValue`, `setValue`, and
  `provideDelegate` by name and arity only because a missing-name or
  wrong-arity candidate is invalid regardless of parameter types,
  mirroring the declaration-shape rules of `K18002` without requiring
  full overload resolution. The trade-off is under-reporting: a
  `getValue` or `setValue` with matching arity but incompatible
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
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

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
  supertype resolves to anything but an interface: a class, a value
  class, an object, an enum class or an annotation class. The other
  supertype checks of the specifier still run; an unresolved delegated
  type and a type alias are skipped. (REQ-6351)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance.rs`);
  anchored on the supertype node.
- **Message template**:
  `"Only an interface can be delegated to with 'by'. '{0}' is a class — delegate to an interface it implements, or drop the 'by' clause."`
- **Counterpart**: `kotlinc["DELEGATION_NOT_TO_INTERFACE"]` in
  `kind.rs`.

### K16002 DelegationInInterface

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in an
  `interface` (or `fun interface`) supertype list, decided purely from
  the CST with no type resolution. An `expect interface` reports
  `K16005` too. (REQ-6352)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance.rs`);
  anchored on the supertype node.
- **Message template**:
  `"An interface cannot use 'by' delegation. Remove the 'by' clause delegating to '{0}'."`
- **Counterpart**: `kotlinc["DELEGATION_IN_INTERFACE"]` in `kind.rs`.

### K16003 DelegatedPropertyInInterface

- **Trigger**: An interface member declares a delegated property. A
  local property, including one recovered in a `when` subject, is
  outside this rule (`DELEGATED_PROPERTY_IN_INTERFACE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is declared in an interface, which cannot hold a delegated property. Remove the 'by' clause, or declare the property in a class."`
- **Counterpart**: `kotlinc["DELEGATED_PROPERTY_IN_INTERFACE"]` in
  `kind.rs`.

### K16008 AbstractDelegatedProperty

- **Trigger**: An `abstract` property has a delegate
  (`ABSTRACT_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is abstract, so it cannot be delegated. Remove 'abstract' or the 'by' clause."`
- **Counterpart**: `kotlinc["ABSTRACT_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16009 ExpectedDelegatedProperty

- **Trigger**: An `expect` property has a delegate
  (`EXPECTED_DELEGATED_PROPERTY`), its own modifier or that of a
  enclosing classifier making it `expect` (`REQ-6353`). The status
  follows member declarations, stopping at expression or body
  boundaries.
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is expected, so it cannot be delegated. Remove 'expect' or the 'by' clause."`
- **Counterpart**: `kotlinc["EXPECTED_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16010 AccessorForDelegatedProperty

- **Trigger**: A delegated property declares an accessor with a body
  (`ACCESSOR_FOR_DELEGATED_PROPERTY`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Delegated property '{0}' cannot declare an accessor with a body, because the delegate supplies it. Remove the accessor body."`
- **Counterpart**: `kotlinc["ACCESSOR_FOR_DELEGATED_PROPERTY"]` in
  `kind.rs`.

### K16011 ConstDelegatedProperty

- **Trigger**: A `const` property has a delegate
  (`CONST_VAL_WITH_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"Property '{0}' is 'const', so it cannot be delegated. Remove 'const' or the 'by' clause."`
- **Counterpart**: `kotlinc["CONST_VAL_WITH_DELEGATE"]` in `kind.rs`.

### K16012 VolatileDelegatedProperty

- **Trigger**: A delegated property has an annotation that resolves to
  `kotlin.jvm.Volatile` or `kotlin.concurrent.Volatile`
  (`VOLATILE_ON_DELEGATE`) (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the annotation, or on its entry in a `@[A B]` group.
- **Message template**:
  `"Delegated property '{0}' cannot be marked '@Volatile', because it has no backing field. Remove '@Volatile'."`
- **Counterpart**: `kotlinc["VOLATILE_ON_DELEGATE"]` in `kind.rs`.

### K16013 UnnamedDelegatedProperty

- **Trigger**: A local or script delegated property is named `_` without
  backticks (`UNNAMED_DELEGATED_PROPERTY`). A member or top-level
  property keeps `_` as its name (`REQ-6353`).
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the `KT_PROPERTY_DELEGATE` (`by ...`) node.
- **Message template**:
  `"A delegated property cannot be named '_'. Give it a name."`
- **Counterpart**: `kotlinc["UNNAMED_DELEGATED_PROPERTY"]` in `kind.rs`.

### K16004 DelegateAnnotationTargetHasNoDelegate

- **Trigger**: a member or top-level property, a `val` or `var`
  parameter of a primary constructor included, with no `by` clause, has
  an annotation with the `delegate` use-site target that resolves. A
  local property, including a `when` subject, is outside this rule.
  (REQ-6354)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/delegation.rs`);
  anchored on the annotation, or on each entry of a `@delegate:[A B]`
  group.
- **Message template**:
  `"'@delegate:' annotations can only be applied to a delegated property. Property '{0}' has no 'by' clause."`
- **Counterpart**:
  `kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"]` in
  `kind.rs`.

### K16005 DelegationInExpectClass

- **Trigger**: a `KT_DELEGATION_SPECIFIER` carrying a `by` clause in a
  class, interface or object that is `expect`, by its own modifier or
  that of an enclosing classifier, inherited through member scopes only.
  The rule reads the CST with no type resolution. (REQ-6355)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance.rs`);
  anchored on the supertype node.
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
- `provideDelegate` (arity `2`) is looked up first among the
  `operator`-marked methods of the receiver (merging multi-bound
  receivers with subtype overrides taking precedence over supertype
  bounds) and then among the `operator`-marked extensions in scope that
  take it. An unmarked `provideDelegate` is ignored as absent. The
  result type of an applicable `provideDelegate` is the receiver of
  `getValue` and `setValue`; when it is unknown, nothing is reported.
- `getValue` (arity `2`) is required, and `setValue` (arity `3`) too for
  a `var`. Only `operator`-marked declarations qualify as applicable; an
  unmarked `getValue` or `setValue` contributes to `K16014`/`K16016`
  instead of satisfying the convention or reporting `K18005`.
- Candidate matching checks arity and `operator` eligibility
  (`params == required_arity` or trailing `vararg`), reading signatures
  from source and bytecode declarations. Candidates that tie report
  `K06015` instead.
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
- **Message template**:
  `"The delegate of this property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one."`
- **Counterpart**: `kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"]` in
  `kind.rs`.

### K16014 DelegateOperatorNoneApplicable

- **Trigger**: The delegate of a local or top-level property has a
  `getValue` or `setValue` that no call fits (including a candidate
  lacking the `operator` modifier)
  (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`), or the nearest scope
  with extensions of the name has several that source declares, none for
  the delegate's type, or the delegate can be null and an extension of
  the name takes only its non-null value, by the receiver type it
  declares or by the bound of its type parameter (`REQ-6356`).
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
- **Message template**:
  `"No '{0}' function of the delegate of this property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16015 DelegateOperatorReturnTypeMismatch

- **Trigger**: The `getValue` of a local or top-level delegated property
  returns a type that isn't a subtype of the property's written type
  (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6356`). A
  non-resolvable delegate expression such as `this` cannot contribute
  the expected getter type to the PCLA system; the open getter type must
  satisfy the written type through its declared bounds.
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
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
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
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
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
- **Message template**:
  `"No '{0}' function of the delegate of this class-level property applies to the property access. Change its parameters to accept the receiver and the property."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"]` in `kind.rs`.

### K16017 DelegatedPropertyMemberOperatorReturnTypeMismatch

- **Trigger**: A class-level delegated property's `getValue` returns a
  type that isn't a subtype of the property's written type
  (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`) (`REQ-6357`).
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`,
  via
  `crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`);
  anchored on the delegate expression.
- **Message template**:
  `"The 'getValue' function of the delegate of this class-level property returns '{0}', but the property's type is '{1}'. Change one of the two types."`
- **Counterpart**:
  `kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"]` in
  `kind.rs`.

### Conditions

| Code     | Condition                       | Kind      | What the fixture shows                                                                         |
| -------- | ------------------------------- | --------- | ---------------------------------------------------------------------------------------------- |
| `K16001` | `open-class`                    | fires     | An open class is delegated to.                                                                 |
| `K16001` | `final-class`                   | fires     | A final class is delegated to.                                                                 |
| `K16001` | `value-class`                   | fires     | A value class is delegated to.                                                                 |
| `K16001` | `object`                        | fires     | An object is delegated to, beside the singleton error.                                         |
| `K16001` | `interface-delegate`            | near-miss | An interface is delegated to.                                                                  |
| `K16001` | `fun-interface`                 | near-miss | A functional interface is delegated to.                                                        |
| `K16001` | `superclass-without-by`         | near-miss | A class is extended without `by`.                                                              |
| `K16001` | `unresolved-supertype`          | unknown   | The delegated type does not resolve.                                                           |
| `K16001` | -                               | gate      | no language feature changes the result                                                         |
| `K16001` | `jdk-class`                     | binary    | A JDK class is delegated to.                                                                   |
| `K16001` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16002` | `interface-delegation`          | fires     | An interface delegates a supertype.                                                            |
| `K16002` | `later-specifier`               | fires     | A later specifier of the list has `by`.                                                        |
| `K16002` | `fun-interface`                 | fires     | A functional interface delegates a supertype.                                                  |
| `K16002` | `expect-interface`              | fires     | An `expect interface` delegates, beside `K16005`.                                              |
| `K16002` | `class-delegation`              | near-miss | A class delegates.                                                                             |
| `K16002` | `plain-supertype`               | near-miss | An interface extends without `by`.                                                             |
| `K16002` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16002` | -                               | gate      | no language feature changes the result                                                         |
| `K16002` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16002` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16003` | `interface-property`            | fires     | An interface declares a delegated property.                                                    |
| `K16003` | `class-property`                | near-miss | A class declares a delegated property.                                                         |
| `K16003` | `companion-property`            | near-miss | A companion object of an interface declares one.                                               |
| `K16003` | `local-property`                | near-miss | A function body in an interface declares one.                                                  |
| `K16003` | `when-subject`                  | near-miss | A recovered delegated property in a when subject is local.                                     |
| `K16003` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16003` | -                               | gate      | no language feature changes the result                                                         |
| `K16003` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16003` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16004` | `val-property`                  | fires     | A `val` without `by`.                                                                          |
| `K16004` | `var-property`                  | fires     | A `var` without `by`.                                                                          |
| `K16004` | `top-level`                     | fires     | A top-level property without `by`.                                                             |
| `K16004` | `constructor-property`          | fires     | A `val` parameter of a primary constructor.                                                    |
| `K16004` | `local-class-property`          | fires     | A constructor `val` of a local class.                                                          |
| `K16004` | `annotation-group`              | fires     | Each annotation of a `@delegate:[A B]` group.                                                  |
| `K16004` | `delegated-property`            | near-miss | The property has a delegate.                                                                   |
| `K16004` | `local-property`                | near-miss | A local property, which this code does not cover.                                              |
| `K16004` | `when-subject`                  | near-miss | An annotated when-subject property is local.                                                   |
| `K16004` | `other-target`                  | near-miss | Other use-site targets and none.                                                               |
| `K16004` | `unresolved-annotation`         | unknown   | The annotation does not resolve to a class, including shadowing by a type parameter.           |
| `K16004` | -                               | gate      | no language feature changes the result                                                         |
| `K16004` | `stdlib-annotation`             | binary    | The annotation comes from the standard library JAR.                                            |
| `K16004` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16005` | `expect-class`                  | fires     | An `expect class` delegates.                                                                   |
| `K16005` | `expect-object`                 | fires     | An `expect object` delegates.                                                                  |
| `K16005` | `nested-class`                  | fires     | A class nested in an `expect class` delegates.                                                 |
| `K16005` | `later-specifier`               | fires     | A later specifier of the list has `by`.                                                        |
| `K16005` | `expect-interface`              | fires     | An `expect interface` delegates, beside `K16002`.                                              |
| `K16005` | `plain-supertype`               | near-miss | An `expect class` lists a supertype without `by`.                                              |
| `K16005` | `non-expect-class`              | near-miss | A class that is not `expect` delegates.                                                        |
| `K16005` | `modifier-named-argument`       | near-miss | An annotation argument is named `expect`.                                                      |
| `K16005` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16005` | -                               | gate      | no language feature changes the result                                                         |
| `K16005` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16005` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16006` | `no-get-value`                  | fires     | The delegate has no `getValue`.                                                                |
| `K16006` | `no-set-value`                  | fires     | A `var` delegate has no `setValue`.                                                            |
| `K16006` | `top-level`                     | fires     | A top-level property.                                                                          |
| `K16006` | `library-extension`             | fires     | Only library extensions on other receivers exist.                                              |
| `K16006` | `type-argument-mismatch`        | fires     | An extension whose type bound excludes the delegate.                                           |
| `K16006` | `receiver-type-argument`        | fires     | The only extension takes another type argument.                                                |
| `K16006` | `provided-delegate`             | fires     | `provideDelegate` returns a type with no `getValue`.                                           |
| `K16006` | `member-get-value`              | near-miss | The delegate declares `getValue`.                                                              |
| `K16006` | `read-write`                    | near-miss | A `var` delegate declares both operators.                                                      |
| `K16006` | `extension-operator`            | near-miss | Extensions that take the delegate.                                                             |
| `K16006` | `unknown-provided-type`         | near-miss | `provideDelegate` has a result of unknown type.                                                |
| `K16006` | `provide-delegate`              | near-miss | `provideDelegate` supplies the operators.                                                      |
| `K16006` | `library-delegate`              | near-miss | Standard library delegates.                                                                    |
| `K16006` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16006` | -                               | gate      | no language feature changes the result                                                         |
| `K16006` | `jdk-delegate`                  | binary    | The delegate is a JDK class.                                                                   |
| `K16006` | `independent-delegates`         | recovery  | A local and a class property are each reported.                                                |
| `K16007` | `no-get-value`                  | fires     | The delegate has no `getValue`.                                                                |
| `K16007` | `no-set-value`                  | fires     | A `var` delegate has no `setValue`.                                                            |
| `K16007` | `nested-class`                  | fires     | Classes nested in a class and declared in a body.                                              |
| `K16007` | `library-extension`             | fires     | Only library extensions on other receivers exist.                                              |
| `K16007` | `provided-delegate`             | fires     | `provideDelegate` returns a type with no `getValue`.                                           |
| `K16007` | `member-get-value`              | near-miss | The delegate declares `getValue`.                                                              |
| `K16007` | `read-write`                    | near-miss | A `var` delegate declares both operators.                                                      |
| `K16007` | `lambda-capture`                | near-miss | The delegate captures a constructor parameter.                                                 |
| `K16007` | `library-delegate`              | near-miss | Standard library delegates.                                                                    |
| `K16007` | `incomplete-lambda-result`      | near-miss | `by lazy` holds an infix generic call as its result.                                           |
| `K16007` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16007` | -                               | gate      | no language feature changes the result                                                         |
| `K16007` | `jdk-delegate`                  | binary    | The delegate is a JDK class.                                                                   |
| `K16007` | `independent-delegates`         | recovery  | A local and a class property are each reported.                                                |
| `K16008` | `abstract-property`             | fires     | An `abstract` property has a delegate.                                                         |
| `K16008` | `concrete-property`             | near-miss | A concrete property of an abstract class has one.                                              |
| `K16008` | `modifier-named-argument`       | near-miss | An annotation argument is named `abstract`.                                                    |
| `K16008` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16008` | -                               | gate      | no language feature changes the result                                                         |
| `K16008` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16008` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16009` | `expect-property`               | fires     | A top-level `expect` property has a delegate.                                                  |
| `K16009` | `expect-class-member`           | fires     | A property of an `expect class` has one.                                                       |
| `K16009` | `expect-object-member`          | fires     | A property of an `expect object` has one.                                                      |
| `K16009` | `nested-declaration`            | fires     | A property of a companion in an `expect class` has one.                                        |
| `K16009` | `executable-body`               | near-miss | A recovered implementation body declares a local delegate.                                     |
| `K16009` | `modifier-named-argument`       | near-miss | An annotation argument is named `expect`.                                                      |
| `K16009` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16009` | -                               | gate      | no language feature changes the result                                                         |
| `K16009` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16009` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16010` | `getter-body`                   | fires     | A delegated property has a getter body.                                                        |
| `K16010` | `setter-body`                   | fires     | A delegated property has a setter body.                                                        |
| `K16010` | `no-accessor`                   | near-miss | A delegated property has no accessor.                                                          |
| `K16010` | `bodiless-setter`               | near-miss | A setter without a body only narrows visibility.                                               |
| `K16010` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16010` | -                               | gate      | no language feature changes the result                                                         |
| `K16010` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16010` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16011` | `const-property`                | fires     | A `const` property has a delegate.                                                             |
| `K16011` | `modifier-named-argument`       | near-miss | An annotation argument is named `const`.                                                       |
| `K16011` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16011` | -                               | gate      | no language feature changes the result                                                         |
| `K16011` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16011` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16012` | `delegate-target`               | fires     | `@delegate:Volatile` on a delegated property.                                                  |
| `K16012` | `import-alias`                  | fires     | The annotation is written under an import alias.                                               |
| `K16012` | `user-annotation`               | near-miss | An annotation of the same name declared in source.                                             |
| `K16012` | `unresolved-annotation`         | unknown   | An annotation that does not resolve.                                                           |
| `K16012` | -                               | gate      | no language feature changes the result                                                         |
| `K16012` | `stdlib-annotation`             | binary    | The annotation comes from the standard library JAR.                                            |
| `K16012` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16013` | `underscore-name`               | fires     | A local delegated property is named `_`.                                                       |
| `K16013` | `script-property`               | fires     | A top-level delegated property of a script is named `_`.                                       |
| `K16013` | `member-underscore`             | near-miss | A class property is spelled `_`, which is its name.                                            |
| `K16013` | `backticked-name`               | near-miss | A property is named with a backticked `_`.                                                     |
| `K16013` | `destructuring`                 | near-miss | A delegated destructuring declaration has no name.                                             |
| `K16013` | -                               | unknown   | the rule reads only the written declaration                                                    |
| `K16013` | -                               | gate      | no language feature changes the result                                                         |
| `K16013` | -                               | binary    | the rule reads no declaration                                                                  |
| `K16013` | `analysis-continues`            | recovery  | a later error is reported after this one                                                       |
| `K16014` | `wrong-arity`                   | fires     | `getValue` takes the wrong number of arguments.                                                |
| `K16014` | `set-value-arity`               | fires     | `setValue` takes the wrong number of arguments.                                                |
| `K16014` | `extension-receivers`           | fires     | Several source extensions, none for the delegate.                                              |
| `K16014` | `nullable-delegate`             | fires     | A nullable delegate of a non-null extension.                                                   |
| `K16014` | `matching-extension`            | near-miss | An extension takes the delegate.                                                               |
| `K16014` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16014` | -                               | gate      | no language feature changes the result                                                         |
| `K16014` | `nullable-delegate`             | binary    | The delegate type is the standard library `String?`.                                           |
| `K16014` | `analysis-continues`            | recovery  | Each of several faulty delegates is reported.                                                  |
| `K16015` | `mismatched-result`             | fires     | `getValue` returns another type.                                                               |
| `K16015` | `nullable-result`               | fires     | `getValue` returns a nullable type.                                                            |
| `K16015` | `extension-result`              | fires     | An extension `getValue` returns another type.                                                  |
| `K16015` | `generic-delegate`              | near-miss | The result has type arguments left to infer.                                                   |
| `K16015` | `directional-getter-constraint` | near-miss | A factory or provider returns a getter whose result is a subtype of the written property type. |
| `K16015` | `pcla-non-resolvable-delegate`  | fires     | A non-resolvable `this` delegate cannot constrain the open getter type.                        |
| `K16015` | `class-type-parameter`          | near-miss | The result is the delegate class type parameter.                                               |
| `K16015` | `free-set-value-result`         | near-miss | The result of `setValue` is free.                                                              |
| `K16015` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16015` | -                               | gate      | no language feature changes the result                                                         |
| `K16015` | `stdlib-delegate`               | binary    | The delegate is a standard library `Int`.                                                      |
| `K16015` | `analysis-continues`            | recovery  | Each of several faulty delegates is reported.                                                  |
| `K16016` | `wrong-arity`                   | fires     | `getValue` takes the wrong number of arguments.                                                |
| `K16016` | `set-value-arity`               | fires     | `setValue` takes the wrong number of arguments.                                                |
| `K16016` | `nullable-delegate`             | fires     | A nullable delegate of a non-null extension.                                                   |
| `K16016` | `extension-operator`            | near-miss | Extensions that take the delegate.                                                             |
| `K16016` | `generic-delegate`              | near-miss | A generic lambda gives a delegate read by extensions.                                          |
| `K16016` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16016` | -                               | gate      | no language feature changes the result                                                         |
| `K16016` | `nullable-delegate`             | binary    | The delegate type is the standard library `String?`.                                           |
| `K16016` | `analysis-continues`            | recovery  | Each of several faulty delegates is reported.                                                  |
| `K16017` | `mismatched-result`             | fires     | `getValue` returns another type.                                                               |
| `K16017` | `subtype-result`                | near-miss | The result is a subtype of the property type.                                                  |
| `K16017` | `generic-delegate`              | near-miss | The result has type arguments left to infer.                                                   |
| `K16017` | `free-set-value-result`         | near-miss | The result of `setValue` is free.                                                              |
| `K16017` | `unresolved-types`              | unknown   | The delegate or the property type does not resolve.                                            |
| `K16017` | -                               | gate      | no language feature changes the result                                                         |
| `K16017` | `stdlib-delegate`               | binary    | The delegate is a standard library `Int`.                                                      |
| `K16017` | `analysis-continues`            | recovery  | Each of several faulty delegates is reported.                                                  |

## Failure paths

- `K16001`: the supertype-list check goes on to the other faults of the
  supertype.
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
