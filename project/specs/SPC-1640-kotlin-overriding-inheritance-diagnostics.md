---
id: SPC-1640
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6201,
    REQ-6202,
    REQ-6203,
    REQ-6204,
    REQ-6205,
    REQ-6206,
    REQ-6207,
    REQ-6208,
    REQ-6209,
    REQ-6210,
    REQ-6211,
    REQ-6212,
  ]
---

# Kotlin overriding and inheritance diagnostics (theme 13)

## Status

- **Implemented codes:** 19 descriptors in
  `crates/vlie-common/src/diagnostics/kind.rs` (`K13001`–`K13019`), all
  `Error` and `Counterpart::Kotlinc`. All 19 are actively emitted and
  covered by gold fixtures under
  `tests/diagnostics/kotlin/13-overriding-and-inheritance/`.
- **Emitting crates:** `vlie-analysis`
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs` for
  `K13001`–`K13010`, `K13012`–`K13019`) and `vlie-parser`
  (`crates/vlie-parser/src/analysis/kotlin/function.rs` for `K13011`).

## Scope

Theme `13` covers Kotlin inheritance and overriding rules over the
assembled supertype and member model: cyclic hierarchies, supertype-list
legality, `override` validity and typing, unimplemented abstract
members, inherited member conflicts, `super` calls, and
secondary-constructor delegation. All 19 descriptors (`K13001`–`K13019`)
are implemented.

## Boundary

- `K13001`–`K13010` and `K13012`–`K13019` run in `vlie-analysis` over
  the resolved model and CST ranges; `K13011` runs in `vlie-parser` as a
  syntax-analysis rule over the CST.
- `K13002` and `K13013`–`K13018` depend only on supertype resolution and
  the resolved declaration's kind and modifiers. `K13001`,
  `K13003`–`K13010` and `K13012` read the override table. They follow
  the cross-theme Kotlin sound-subset policy (`SPC-1500`), preferring
  under-reporting over false positives on valid Kotlin code.
- `K13003`–`K13010` check named classes, interfaces and object
  declarations, including companion objects. Local classes, object
  literals and enum entry bodies are outside their scope.
- Hand-offs to other themes:
- Abstract member accessed through `super`: `K07005` (`SPC-1580`).
- `super` availability and ambiguity: `K07002` and `K07003`
  (`SPC-1580`).
- Enum/value/sealed supertype restrictions: `K14026`, `K14027`,
  `K14028`, `K14029`, `K14036` (`SPC-1650`).
- Interface delegation errors (`by`): `K16001`, `K16002`, `K16005`
  (`SPC-1670`).
- Cyclic constructor delegation, `super(...)` in an enum constructor,
  and supertype initialization without a primary constructor: `K24002`,
  `K24003`, `K24004` (`SPC-1750`).

## Override table

`vlie_infer::override_table` is a Salsa query over one class and a
Kotlin class view. `KotlinOverrideRulesCheck`, the data class facets
(`SPC-1650`), the `fun interface` count, the cycle check and the `super`
call check read it, and none of them walks supertypes itself.

- **Sources.** Every supertype is read from its `TypeDecl`, from source
  and class files alike. A signature takes the type arguments the class
  gives the supertype. A Java signature is read in Kotlin types with
  platform nullability. A compiled Kotlin class's supertypes are those
  its metadata names, not the JVM interfaces its class file lists, and
  its member names and modality come from the metadata. Private and
  static members are left out. When a class or supertype delegates an
  interface with `by`, the override table models concrete forwarding
  members for the delegated interface and its superinterfaces, skipping
  `Any`'s exact `equals(Any?)`, `hashCode()`, and `toString()`
  signatures (while retaining non-`Any` overloads such as
  `equals(String)`) and deferring to direct overrides on the delegating
  class. Single-delegate signatures satisfy the slot on the delegating
  class and its subclasses, unrelated abstract members remain required,
  and two `by` clauses supplying the same signature without a direct
  override produce a `K13006` conflict. `equals`, `hashCode` and
  `toString` of `Any` are always present, returning `Boolean`, `Int` and
  `String`.
- **Visibility.** A Java package-private member of another package than
  the class is inaccessible: the class neither overrides nor calls it,
  and it implements nothing there. An abstract one is still left
  unimplemented.
- **Signatures.** Two members have one signature when they agree on
  name, kind (function or property), extension receiver, context and
  value parameter types, `vararg` and type parameter count. The other
  member's type parameters are renamed to the first's. Kotlin types also
  agree on nullability; a Java or platform type accepts either. Types
  that differ in nullability, a classifier or an argument's classifier
  make two signatures, also when their JVM erasures agree.
- **Uncertainty.** A comparison is uncertain when a type does not
  resolve, as under a raw Java supertype, or when two types differ in a
  way the model can't decide, such as a projection alone.
- **Records.** For each declared member, the inherited members it
  overrides directly. For each inherited signature, the members that no
  other of them overrides, which the class has to agree with.
- **Completeness.** The table is complete when the hierarchy is acyclic,
  every supertype resolves, and every declaration can be read: a Kotlin
  builtin that no library declares, and a class file that cannot be read
  or whose metadata does not decode, make it incomplete. A rule that
  claims a member is absent reports nothing on an incomplete table or an
  uncertain signature.

## Behaviour

Every descriptor in theme `13` has severity `Error`.

| Code     | Name                                        | Severity | Counterpart                                                                                                                                                                          | Stage                                                             | Fixtures |
| -------- | ------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------- | -------- |
| `K13001` | `KCyclicInheritance`                        | Error    | `kotlinc["CYCLIC_INHERITANCE_HIERARCHY"]`                                                                                                                                            | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 3        |
| `K13002` | `KSupertypeInitializedInInterface`          | Error    | `kotlinc["SUPERTYPE_INITIALIZED_IN_INTERFACE"]`                                                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13013` | `KNullableSupertype`                        | Error    | `kotlinc["NULLABLE_SUPERTYPE"]`                                                                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13014` | `KSingletonInSupertype`                     | Error    | `kotlinc["SINGLETON_IN_SUPERTYPE"]`                                                                                                                                                  | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13015` | `KSupertypeNotAClassOrInterface`            | Error    | `kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"]`                                                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13016` | `KFinalSupertype`                           | Error    | `kotlinc["FINAL_SUPERTYPE"]`                                                                                                                                                         | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 2        |
| `K13017` | `KManyClassesInSupertypeList`               | Error    | `kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"]`                                                                                                                                          | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13018` | `KSupertypeAppearsTwice`                    | Error    | `kotlinc["SUPERTYPE_APPEARS_TWICE"]`                                                                                                                                                 | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                | 1        |
| `K13003` | `KNothingToOverride`                        | Error    | `kotlinc["NOTHING_TO_OVERRIDE", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"]`                                                                                                                 | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 15       |
| `K13004` | `KOverridingFinalMember`                    | Error    | `kotlinc["OVERRIDING_FINAL_MEMBER"]`                                                                                                                                                 | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 7        |
| `K13005` | `KAbstractMemberNotImplemented`             | Error    | `kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"]` | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 21       |
| `K13006` | `KInheritedMemberConflict`                  | Error    | `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN"]`                                    | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 8        |
| `K13007` | `KOverrideReturnTypeMismatch`               | Error    | `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                                                        | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 9        |
| `K13008` | `KOverridePropertyTypeMismatch`             | Error    | `kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                     | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 8        |
| `K13009` | `KVarOverriddenByVal`                       | Error    | `kotlinc["VAR_OVERRIDDEN_BY_VAL"]`                                                                                                                                                   | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 5        |
| `K13010` | `KSuspendOverrideMismatch`                  | Error    | `kotlinc["NON_SUSPEND_OVERRIDDEN_BY_SUSPEND", "SUSPEND_OVERRIDDEN_BY_NON_SUSPEND"]`                                                                                                  | `vlie-analysis` (`semantic/kotlin/inheritance/override_rules.rs`) | 6        |
| `K13011` | `KDefaultValueInOverride`                   | Error    | `kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"]`                                                                                                                                   | `vlie-parser` (`analysis/kotlin/function.rs`)                     | 2        |
| `K13012` | `KSuperCallWithDefaultParameters`           | Error    | `kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"]`                                                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance/super_calls.rs`)    | 7        |
| `K13019` | `KPrimaryConstructorDelegationCallExpected` | Error    | `kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"]`                                                                                                                            | `vlie-analysis` (`semantic/kotlin/inheritance/super_calls.rs`)    | 3        |

### K13001 CyclicInheritance

- **Trigger:** `KotlinCyclicInheritanceCheck` visits `KT_CLASS_DECL` and
  `KT_OBJECT_DECL` with a supertype list and reports when the override
  table marks the class cyclic: following direct supertypes, each class
  once, leads back to it. An unresolved supertype ends that branch.
  (REQ-6201)
- **Message:**
  `"Cyclic inheritance: '{0}' is a supertype of itself. Break the cycle by removing one of the supertype relationships."`
- **Compiler reference:** `kotlinc["CYCLIC_INHERITANCE_HIERARCHY"]`.

### K13002 SupertypeInitializedInInterface

- **Trigger**: An interface's supertype entry carries a constructor
  call, which an interface cannot make
  (`SUPERTYPE_INITIALIZED_IN_INTERFACE`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is initialized with a constructor call in an interface's supertype list, but an interface has no constructor to call. Remove the '()'."`
- **Counterpart**: `kotlinc["SUPERTYPE_INITIALIZED_IN_INTERFACE"]` in
  `kind.rs`.

### K13013 NullableSupertype

- **Trigger**: A nullable type is named as a supertype
  (`NULLABLE_SUPERTYPE`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is a nullable type, so it cannot be a supertype. Remove the '?'."`
- **Counterpart**: `kotlinc["NULLABLE_SUPERTYPE"]` in `kind.rs`.

### K13014 SingletonInSupertype

- **Trigger**: An object is named as a supertype
  (`SINGLETON_IN_SUPERTYPE`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is an object, so it cannot be a supertype. Extend or implement a class or interface instead."`
- **Counterpart**: `kotlinc["SINGLETON_IN_SUPERTYPE"]` in `kind.rs`.

### K13015 SupertypeNotAClassOrInterface

- **Trigger**: An enum class or annotation class is named as a supertype
  (`SUPERTYPE_NOT_A_CLASS_OR_INTERFACE`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is an enum class or an annotation class, so it cannot be a supertype. Extend or implement a class or interface instead."`
- **Counterpart**: `kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"]` in
  `kind.rs`.

### K13016 FinalSupertype

- **Trigger**: A `final` class is named as a superclass
  (`FINAL_SUPERTYPE`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is final, so it cannot be a supertype. Mark it 'open', or extend another class."`
- **Counterpart**: `kotlinc["FINAL_SUPERTYPE"]` in `kind.rs`.

### K13017 ManyClassesInSupertypeList

- **Trigger**: A supertype list names a second class
  (`MANY_CLASSES_IN_SUPERTYPE_LIST`) (`REQ-6202`).
- **Message template**:
  `"'{0}' is a second class in the supertype list, which allows only one class. Keep one class and make the others interfaces."`
- **Counterpart**: `kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"]` in
  `kind.rs`.

### K13018 SupertypeAppearsTwice

- **Trigger**: A supertype is listed twice (`SUPERTYPE_APPEARS_TWICE`)
  (`REQ-6202`).
- **Message template**:
  `"'{0}' is listed more than once as a supertype. Remove the duplicate."`
- **Counterpart**: `kotlinc["SUPERTYPE_APPEARS_TWICE"]` in `kind.rs`.

### K13003 NothingToOverride

- **Trigger:** An `override` member has the signature of no member of
  any supertype and of no `Any` member, or only of inaccessible ones. An
  overload of the same name does not count. It needs a complete table
  and no uncertain signature of that name. (REQ-6203)
- **Message:**
  `"'{0}' overrides nothing: no supertype declares a visible member with this signature. Remove 'override', or match the name and parameter types of a super member."`
- **Compiler reference:**
  `kotlinc["NOTHING_TO_OVERRIDE", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"]`.

### K13004 OverridingFinalMember

- **Trigger:** A member an `override` overrides directly is `final`. A
  Kotlin class member is final unless it is `open`, `abstract` or itself
  an `override` without `final`; a member of an interface or a Java
  class only when it says `final`. A compiled Kotlin member's modality
  comes from its metadata. It needs a complete table. (REQ-6204)
- **Message:**
  `"'{0}' in '{1}' is final and cannot be overridden. Mark the super member 'open', or remove 'override'."`
- **Compiler reference:** `kotlinc["OVERRIDING_FINAL_MEMBER"]`.

### K13005 AbstractMemberNotImplemented

- **Trigger:** A concrete class or object inherits a signature that the
  class does not declare (directly or through a single `by` delegation),
  that no superclass member implements, and that is abstract in a
  superclass, or abstract in an interface with no implementation beside
  it. `abstract`, `sealed` and `expect` classes, interfaces, enums,
  annotation classes and `@Parcelize` classes are exempt. The first such
  member is reported. It needs a complete table. (REQ-6205)
- **Mapped types:** A requirement comes from the Kotlin type, never from
  the Java type it stands for, such as `java.util.List`. Under a Java
  superclass, the members of Kotlin builtins and of mapped types, the
  nested `MutableMap.MutableEntry` included, are not requirements, and a
  property such as `size` or `message` implements the Java method it
  maps to.
- **Message:**
  `"Class '{0}' is not abstract and does not implement abstract member '{1}'. Implement it, or mark '{0}' abstract."`
- **Compiler reference:**
  `kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"]`.

### K13006 InheritedMemberConflict

- **Trigger:** A class, interface or object inherits, for one signature
  it does not declare, an implementation from its superclass and another
  from an interface; or, with no superclass member, several interface
  members of which at least one is implemented. A member that another
  inherited member overrides does not count. It needs a complete table,
  and classes using `by` delegation are exempt. (REQ-6206)
- **Message:**
  `"Class '{0}' inherits conflicting members named '{1}' from unrelated supertypes. Override '{1}' to disambiguate."`
- **Compiler reference:**
  `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN"]`.

### K13007 OverrideReturnTypeMismatch

- **Trigger:** An `override` function's return type is not a subtype of
  the return type of a member it overrides directly, nullability and
  type arguments included. A block body without a declared type returns
  `Unit`; an inferred expression body type and an unresolved type are
  skipped. A Java collection return type accepts the Kotlin collection
  that maps to it, when each type argument fits. (REQ-6207)
- **Message:**
  `"Return type of '{0}' is not a subtype of the overridden member's return type. Make it conform to the overridden member."`
- **Compiler reference:** `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`.

### K13008 OverridePropertyTypeMismatch

- **Trigger:** An `override` property's declared type does not conform
  to the type of a property it overrides directly: a `var` overriding a
  `var` keeps the exact type, and any other override has a subtype.
  Inferred and unresolved types are skipped. (REQ-6208)
- **Message:**
  `"Type of override property '{0}' does not conform to the overridden property's type. Keep the exact type of a 'var', or narrow a 'val' to a subtype."`
- **Compiler reference:**
  `kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"]`.

### K13009 VarOverriddenByVal

- **Trigger:** An `override val`, in the class body or the primary
  constructor, overrides a `var` property. (REQ-6209)
- **Message:**
  `"'val' property '{0}' cannot override a 'var' property. Declare '{0}' as 'var', or change the supertype member to 'val'."`
- **Compiler reference:** `kotlinc["VAR_OVERRIDDEN_BY_VAL"]`.

### K13010 SuspendOverrideMismatch

- **Trigger:** An `override` function's `suspend` modifier differs from
  that of a member it overrides directly. (REQ-6210)
- **Message:**
  `"'suspend' modifier of override '{0}' does not match the overridden member. Match the overridden member's 'suspend' modifier."`
- **Compiler reference:**
  `kotlinc["NON_SUSPEND_OVERRIDDEN_BY_SUSPEND", "SUSPEND_OVERRIDDEN_BY_NON_SUSPEND"]`.

### K13011 DefaultValueInOverride

- **Trigger:** The syntax-analysis check `DefaultValueInOverride` visits
  each `KT_FUN_DECL` carrying `override` and flags every `KT_PARAM` that
  has a direct-child `EQ` token at that parameter. (REQ-6211)
- **Message:**
  `"An overriding function cannot specify default values for its parameters. Remove the default; the overridden declaration's defaults are inherited."`
- **Compiler reference:**
  `kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"]`.

### K13012 SuperCallWithDefaultParameters

- **Trigger**: A `super.member(...)` call omits arguments that only have
  a value through a default parameter
  (`SUPER_CALL_WITH_DEFAULT_PARAMETERS`) (`REQ-6212`). The candidates
  are the functions of that name in the override table of the type
  `super` names. The check needs one parameter count that takes the
  call's arguments by leaving defaults out, and no function that takes
  exactly that many; an incomplete table or a `vararg` silences it. The
  type `super` names in an unqualified call is the one candidate
  supertype `K07003` selects (`SPC-1580`); with none or several, nothing
  is reported here. Trailing lambdas fill the last parameters.
- **Message template**:
  `"The 'super' call to '{0}' relies on default parameter values, which are not available through 'super'. Supply every argument explicitly."`
- **Counterpart**: `kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"]` in
  `kind.rs`.

### K13019 PrimaryConstructorDelegationCallExpected

- **Trigger**: A secondary constructor of a class with a primary
  constructor does not delegate to it with `this(...)`
  (`PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED`) (`REQ-6212`).
- **Message template**:
  `"A secondary constructor of '{0}' must delegate to the primary constructor with 'this(...)'. Add the call."`
- **Counterpart**:
  `kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"]` in
  `kind.rs`.

### Conditions

The conditions of the rules that read the override table (`REQ-9433`).

| Code     | Condition                                          | What the fixture shows                                                                          |
| -------- | -------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `K13003` | `no-such-member`                                   | an `override` of a name no supertype has                                                        |
| `K13003` | `other-signature`                                  | an overload of an inherited name with other parameters, arity or nullability                    |
| `K13003` | `same-erasure`                                     | parameter types that differ only in a type argument                                             |
| `K13003` | `package-private-member`                           | an `override` of a package-private member of another package                                    |
| `K13003` | `near-miss`                                        | overrides of substituted, defaulted and suspend members                                         |
| `K13003` | `same-package-member`                              | near miss: an `override` of a package-private member of the same package                        |
| `K13003` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13003` | `raw-java-supertype`                               | a signature from a raw Java supertype                                                           |
| `K13003` | `binary`                                           | a member missing from a JDK class                                                               |
| `K13003` | `binary-package-private`                           | a package-private method of a JDK class                                                         |
| `K13003` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13003` | `beside-outer-namesake`                            | a member of a nested class beside an outer namesake                                             |
| `K13003` | `nested-class`                                     | a member of a nested class named through a qualifier                                            |
| `K13004` | `final-member`                                     | an `override` of a member that is not `open`                                                    |
| `K13004` | `near-miss`                                        | overrides of `open` and interface members                                                       |
| `K13004` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13004` | `binary`                                           | `Thread.join`, final in its class file                                                          |
| `K13004` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13005` | `abstract-member`                                  | an inherited abstract member left out                                                           |
| `K13005` | `same-erasure`                                     | an implementation whose type arguments differ                                                   |
| `K13005` | `invisible-abstract-member`                        | an abstract package-private member of another package                                           |
| `K13005` | `near-miss`                                        | every abstract member implemented                                                               |
| `K13005` | `package-private-implemented`                      | near miss: a superclass implements the package-private member                                   |
| `K13005` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13005` | `raw-java-supertype`                               | an implementation for a raw Java supertype                                                      |
| `K13005` | `binary`                                           | a `Comparable` implementation left out                                                          |
| `K13005` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13005` | `interface-first`                                  | an abstract member of an interface listed before the class                                      |
| `K13005` | `interface-last`                                   | an abstract member of an interface listed after the class                                       |
| `K13005` | `nested-class-with-a-member-namesake`              | a nested supertype that shares a name with a member                                             |
| `K13005` | `abstract-delegating-base-subclass`                | near miss: concrete subclasses of abstract `by`-delegating classes (including `equals(String)`) |
| `K13005` | `abstract-delegating-base-extra-abstract`          | a subclass of an abstract `by`-delegating base missing an unrelated abstract member             |
| `K13005` | `concrete-delegating-class-missing-abstract`       | a concrete `by`-delegating class missing an abstract member from another interface              |
| `K13005` | `abstract-member-suppressed-by-kotlinc-file-name`  | near miss: `@file:Suppress("abstract_member_not_implemented")` silences `K13005`                |
| `K13005` | `abstract-member-suppressed-by-kotlinc-class-name` | class-scoped `@Suppress("ABSTRACT_MEMBER_NOT_IMPLEMENTED")` with an unsuppressed sibling        |
| `K13005` | `abstract-member-not-suppressed-by-code-or-all`    | `@Suppress("K13005")` and `@Suppress("all")` leave `K13005` visible                             |
| `K13006` | `class-and-interface`                              | a superclass and an interface implementation                                                    |
| `K13006` | `conflicting-delegates`                            | two `by` delegation clauses supplying the same signature without a direct override              |
| `K13006` | `two-interfaces`                                   | an abstract and a default member of two interfaces                                              |
| `K13006` | `near-miss`                                        | a class that overrides the member of both supertypes                                            |
| `K13006` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13006` | `binary`                                           | a source default beside `Runnable.run`                                                          |
| `K13006` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13006` | `two-implementations`                              | an abstract property beside one implementation                                                  |
| `K13007` | `return-type`                                      | a return type that is no subtype                                                                |
| `K13007` | `any-member`                                       | the return types of `equals`, `hashCode` and `toString`                                         |
| `K13007` | `near-miss`                                        | covariant return types                                                                          |
| `K13007` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13007` | `binary`                                           | `Runnable.run` returning `Int`                                                                  |
| `K13007` | `binary-mapped-arguments`                          | Java collection returns with fitting and unfitting type arguments                               |
| `K13007` | `recovery`                                         | one report, with the later classes still read                                                   |
| `K13008` | `var-narrowed`                                     | a `var` whose type is narrowed                                                                  |
| `K13008` | `property-type`                                    | a property type that is no subtype                                                              |
| `K13008` | `near-miss`                                        | a `val` whose type is narrowed                                                                  |
| `K13008` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13008` | `binary`                                           | `Throwable.message` given another type                                                          |
| `K13008` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13009` | `body-property`                                    | an `override val` in the body over a `var`                                                      |
| `K13009` | `constructor-property`                             | an `override val` in the primary constructor                                                    |
| `K13009` | `near-miss`                                        | an `override var` over a `val`                                                                  |
| `K13009` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13009` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13010` | `suspend-over-plain`                               | a `suspend` override of a plain function                                                        |
| `K13010` | `plain-over-suspend`                               | a plain override of a `suspend` function                                                        |
| `K13010` | `near-miss`                                        | matching `suspend` modifiers                                                                    |
| `K13010` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13010` | `binary`                                           | a `suspend` override of `Runnable.run`                                                          |
| `K13010` | `recovery`                                         | one report, with the later members still read                                                   |
| `K13012` | `omitted-default`                                  | a `super` call that leaves a defaulted argument out                                             |
| `K13012` | `near-miss`                                        | a `super` call that passes every argument                                                       |
| `K13012` | `unresolved-supertype`                             | an unresolved supertype                                                                         |
| `K13012` | `binary`                                           | `Random.nextBytes`, chosen among its overloads by argument count                                |
| `K13012` | `recovery`                                         | one report, with the later members still read                                                   |

No rule here has a `gate` row, since no language level changes a result.
`K13009` has no `binary` row: neither the JDK nor the standard library
declares a `var` a subclass can override.

## Failure paths

- `K13001`: the supertype traversal visits each class once, reports once
  per declaration participating in the cycle, and treats the cyclic edge
  as `Any`/`TypeKind::Error`.
- `K13002` and `K13013`–`K13018`: the invalid supertype edge is treated
  as `Any`/`TypeKind::Error` while remaining valid supertypes stay
  attached.
- `K13003`: the member remains registered as a plain declaration.
- `K13004`, `K13007`, `K13008`, `K13009`, and `K13010`: the overriding
  member remains registered with its declared signature.
- `K13005`: the class continues analysis as inheriting the abstract
  member signatures.
- `K13006`: resolution selects one inherited member so downstream call
  sites keep typing.
- `K13011`: the restated default expression is ignored while the
  function signature remains intact.
- `K13012` and `K13019`: the `super` call or constructor delegation
  remains registered without introducing a poison type.
