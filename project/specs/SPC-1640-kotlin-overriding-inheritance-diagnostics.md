---
id: SPC-1640
artifact: spec
status: live
revised: 2027-01-02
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
  `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
  (`K13001`–`K13019`), all `Error` and `Counterpart::Kotlinc`. All 19
  are actively emitted and covered by gold fixtures under
  `tests/diagnostics/kotlin/`, mostly in
  `13-overriding-and-inheritance/`.
- **Emitting crate:** `vlie-analysis`
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance.rs`
  and the semantic `inheritance/` modules, plus `hir/super_calls.rs`).

## Scope

Theme `13` covers Kotlin inheritance and overriding rules over the
assembled supertype and member model: cyclic hierarchies, supertype-list
legality, `override` validity and typing, unimplemented abstract
members, inherited member conflicts, `super` calls, and
secondary-constructor delegation. All 19 descriptors (`K13001`–`K13019`)
are implemented.

## Boundary

- Every code runs in `vlie-analysis` over the resolved model and CST
  ranges.
- `K13002` and `K13013`–`K13018` depend only on supertype resolution and
  the resolved declaration's kind and modifiers. `K13001`,
  `K13003`–`K13011` read the override table. `K13012` runs in HIR
  analysis and reads the selected call's resolved argument mapping. They
  follow the cross-theme Kotlin sound-subset policy (`SPC-1500`),
  preferring under-reporting over false positives on valid Kotlin code.
- The supertype-list rules are independent: each entry reports every
  rule it breaks, in any kind of class, interface or object, also beside
  `K14018`, `K14026`, `K16001`, `K16002` and `K16005`. Only a type
  parameter (`K13015`) and an entry that doesn't resolve end the rules
  for an entry, and an unresolved entry still reports what its syntax
  shows (`K13002`, `K13013`, `K16002`, `K16005`).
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

`vlie_inference_bodies::override_table` is a Salsa query over one class
and a Kotlin class view. `KotlinOverrideRulesCheck`, the data class
facets (`SPC-1650`), the `fun interface` count, the cycle check and the
`super` call check read it, and none of them walks supertypes itself.
Java signature enhancement also reads matching overridden members from
the table, with Kotlin qualifiers already substituted through the owner
(SPC-0530).

- **Sources.** Every supertype is read from its `TypeDecl`, from source
  and class files alike. A signature takes the type arguments the class
  gives the supertype. A Java signature is read in Kotlin types with
  platform nullability. A compiled Kotlin class's supertypes are those
  its metadata names, not the JVM interfaces its class file lists, and
  its member names and modality come from the metadata. Private and
  static members are left out. Mapped Kotlin supertypes contribute the
  Java declarations exposed by the supertype member policy (SPC-0530),
  with their Java owner relationships so inherited defaults retain their
  override order. `equals`, `hashCode` and `toString` of `Any` are
  always present, returning `Boolean`, `Int` and `String`.
- **Delegated members.** A class that delegates an interface with `by`
  implements each of the interface's members, own and inherited, but not
  those it declares itself, final ones and Java `default` methods, which
  it inherits as they are, nor the exact `equals(Any?)`, `hashCode()`
  and `toString()` of `Any`, whose overloads such as `equals(String)` it
  does implement. The delegated members are the class's own in its table
  and in those of its subclasses. They override what the superclass and
  the other interfaces declare with the same signature, and an overload
  of another signature stays. Two delegates with one signature conflict
  (`K13006`) unless the class overrides the member. An abstract member
  that no delegate has is checked as in any other class.
- **Visibility.** A Java package-private member of another package than
  the class is inaccessible: the class neither overrides nor calls it,
  and it implements nothing there. An abstract one is still left
  unimplemented.
- **Signatures.** Two members have one signature when they agree on
  name, kind (function or property), extension receiver, context and
  value parameter types, and the count and upper bounds of their type
  parameters. A variable-arity marker does not distinguish an override
  from its array-parameter declaration. Where one member is fixed-arity,
  compare the other's vararg as its array type, using JVM component
  erasure to distinguish primitive and reference arrays. The other
  member's type parameters are renamed to the first's, preserving each
  occurrence's nullability so a Java member's platform type variable
  stays flexible. Kotlin types also agree on nullability; a Java or
  platform type accepts either. A predefined definitely non-null Java
  signature component remains distinct from a Kotlin type variable whose
  bounds admit null, including nested generic arguments. An unannotated
  Java platform variable matches the definitely non-null occurrence of
  the same variable so its override inherits that qualifier. Types that
  differ in nullability, a classifier or an argument's classifier make
  two signatures, also when their JVM erasures agree. `<S> set(S)` and
  `<S : Any> set(S)` so are two functions. Upper bounds are read from
  source or from the class file's metadata, take the type arguments that
  the class gives the supertype, and match in any order. Modeled Kotlin
  builtin classifiers and their arguments are known for signature
  comparisons even without a standard library in the reader's classpath.
- **Uncertainty.** A comparison is uncertain when a type does not
  resolve, as under a raw Java supertype, or when two types differ in a
  way the model can't decide, such as a projection alone. A failed
  return or property comparison is also uncertain if a class in either
  type or its substituted supertype arguments has an incomplete nominal
  hierarchy. Modeled builtins contribute their known hierarchy even when
  their member declarations are unavailable.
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

| Code     | Name                                        | Severity | Counterpart                                                                                                                                                                          | Stage                                                                         |
| -------- | ------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------- |
| `K13001` | `KCyclicInheritance`                        | Error    | `kotlinc["CYCLIC_INHERITANCE_HIERARCHY"]`                                                                                                                                            | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13002` | `KSupertypeInitializedInInterface`          | Error    | `kotlinc["SUPERTYPE_INITIALIZED_IN_INTERFACE"]`                                                                                                                                      | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13013` | `KNullableSupertype`                        | Error    | `kotlinc["NULLABLE_SUPERTYPE"]`                                                                                                                                                      | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13014` | `KSingletonInSupertype`                     | Error    | `kotlinc["SINGLETON_IN_SUPERTYPE"]`                                                                                                                                                  | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13015` | `KSupertypeNotAClassOrInterface`            | Error    | `kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"]`                                                                                                                                      | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13016` | `KFinalSupertype`                           | Error    | `kotlinc["FINAL_SUPERTYPE"]`                                                                                                                                                         | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13017` | `KManyClassesInSupertypeList`               | Error    | `kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"]`                                                                                                                                          | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13018` | `KSupertypeAppearsTwice`                    | Error    | `kotlinc["SUPERTYPE_APPEARS_TWICE"]`                                                                                                                                                 | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                |
| `K13003` | `KNothingToOverride`                        | Error    | `kotlinc["NOTHING_TO_OVERRIDE", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"]`                                                                                                                 | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13004` | `KOverridingFinalMember`                    | Error    | `kotlinc["OVERRIDING_FINAL_MEMBER"]`                                                                                                                                                 | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13005` | `KAbstractMemberNotImplemented`             | Error    | `kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"]` | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13006` | `KInheritedMemberConflict`                  | Error    | `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN"]`                                    | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13007` | `KOverrideReturnTypeMismatch`               | Error    | `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                                                        | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13008` | `KOverridePropertyTypeMismatch`             | Error    | `kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                     | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13009` | `KVarOverriddenByVal`                       | Error    | `kotlinc["VAR_OVERRIDDEN_BY_VAL"]`                                                                                                                                                   | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13010` | `KSuspendOverrideMismatch`                  | Error    | `kotlinc["NON_SUSPEND_OVERRIDDEN_BY_SUSPEND", "SUSPEND_OVERRIDDEN_BY_NON_SUSPEND"]`                                                                                                  | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13011` | `KDefaultValueInOverride`                   | Error    | `kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"]`                                                                                                                                   | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/override_rules.rs`) |
| `K13012` | `KSuperCallWithDefaultParameters`           | Error    | `kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"]`                                                                                                                                      | `vlie-analysis-inheritance-kotlin` (`hir/super_calls.rs`)                     |
| `K13019` | `KPrimaryConstructorDelegationCallExpected` | Error    | `kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"]`                                                                                                                            | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/super_calls.rs`)    |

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

- **Trigger**: A type parameter in scope is named as a supertype
  (`SUPERTYPE_NOT_A_CLASS_OR_INTERFACE`) (`REQ-6202`). A member class
  that isn't `inner`, and a member object, have no type parameter of an
  enclosing declaration in scope. The name of a local class nearer than
  the type parameter is that class. The nullable form `T?` is a type
  parameter too.
- **Message template**:
  `"'{0}' is a type parameter, so it cannot be a supertype. Extend or implement a class or interface instead."`
- **Counterpart**: `kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"]` in
  `kind.rs`.

### K13016 FinalSupertype

- **Trigger**: A `final` class is named as a superclass
  (`FINAL_SUPERTYPE`) (`REQ-6202`), of an interface too. Enum classes,
  annotation classes and records are final. The class kind and modality
  are read from the declaration resolved in the enclosing lexical scope,
  including classifiers declared by a companion and visible from its
  containing class. Sealed interfaces remain valid supertypes.
- **Message template**:
  `"'{0}' is final, so it cannot be a supertype. Mark it 'open', or extend another class."`
- **Counterpart**: `kotlinc["FINAL_SUPERTYPE"]` in `kind.rs`.

### K13017 ManyClassesInSupertypeList

- **Trigger**: A supertype list names a second class
  (`MANY_CLASSES_IN_SUPERTYPE_LIST`) (`REQ-6202`). Everything but an
  interface counts: a final class, an object, and a class in the list of
  an interface, an enum class or a value class. `Any` counts when it is
  written and doesn't when a type alias names it.
- **Message template**:
  `"'{0}' is a second class in the supertype list, which allows only one class. Keep one class and make the others interfaces."`
- **Counterpart**: `kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"]` in
  `kind.rs`.

### K13018 SupertypeAppearsTwice

- **Trigger**: A supertype is listed twice (`SUPERTYPE_APPEARS_TWICE`)
  (`REQ-6202`), also through a type alias. A repeated class is a second
  class too (`K13017`).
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
  annotation classes and `@Parcelize` classes are exempt. An annotation
  named as a supertype gives nothing to implement. The first such member
  is reported. It needs a complete table. (REQ-6205)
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
  it does not declare, two implementations, from its superclass and an
  interface or from two interfaces; or an implementation of one
  interface beside an abstract member of another. A member that another
  inherited member overrides does not count. The check needs a complete
  table and reports one conflict, preferring a conflict between
  delegates. (REQ-6206)
- **Superclass:** An implementation of the superclass settles the
  abstract members of interfaces. An abstract superclass member beside
  one interface implementation is `K13005`. Beside two implementations
  it is a conflict in a concrete class, and is left to the subclasses of
  an abstract or sealed one.
- **Type arguments:** An interface with type parameters whose type
  arguments a class gives, such as `class A : I<String>`, contributes
  its members as that class's own. An implementation among them settles
  the abstract members of other interfaces, and an abstract one is
  settled by any implementation. `class_settles_arguments` looks for the
  type nearest to the class that settles the type arguments of the
  member's owner. An interface that gives them changes nothing.
- **Delegates:** A single delegate implements its own signatures. Other
  inherited signatures remain subject to the same checks. Two delegates
  supplying the same signature require an explicit override.
- **Exempt:** An enum class, whose entries settle the member, an
  annotation class and an `expect` class.
- **Message:**
  `"Class '{0}' inherits conflicting members named '{1}' from unrelated supertypes. Override '{1}' to disambiguate."`
- **Compiler reference:**
  `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN"]`.

### K13007 OverrideReturnTypeMismatch

- **Trigger:** An `override` function's return type is not a subtype of
  the return type of a member it overrides directly, nullability and
  type arguments included. Method type parameters are renamed by
  position while preserving occurrence nullability, so a Java platform
  return type can be overridden with the corresponding nullable Kotlin
  type (SPC-0500). A block body without a declared type returns `Unit`;
  an inferred expression body type and an unresolved type are skipped.
  The shared subtype checker follows source generic supertypes,
  including interfaces implemented by delegation, with the type
  arguments substituted in the reading compilation's view. A Java
  collection return type accepts the Kotlin collection that maps to it,
  when each type argument fits. (REQ-6207, REQ-9716)
- **Message:**
  `"Return type of '{0}' is not a subtype of the overridden member's return type. Make it conform to the overridden member."`
- **Compiler reference:** `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`.

### K13008 OverridePropertyTypeMismatch

- **Trigger:** An `override` property's declared type does not conform
  to the type of a property it overrides directly: a `var` overriding a
  `var` keeps the exact type, and any other override has a subtype.
  Inferred and unresolved types are skipped. A covariant `val` uses the
  same substituted supertype comparison as a function return. (REQ-6208)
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

- **Trigger:** A parameter of an `override` function in a class body
  declares a default value. A function of a named class or object that
  overrides no member is not reported, so `K13003` or the unresolved
  supertype stands alone. In an object literal or an enum entry, which
  have no override table, the `override` modifier is taken as written.
  (REQ-6211)
- **Message:**
  `"An overriding function cannot specify default values for its parameters. Remove the default; the overridden declaration's defaults are inherited."`
- **Compiler reference:**
  `kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"]`.

### K13012 SuperCallWithDefaultParameters

- **Trigger**: A `super.member(...)` call resolves to a method that has
  a default value and leaves out an argument
  (`SUPER_CALL_WITH_DEFAULT_PARAMETERS`) (`REQ-6212`). The HIR check
  reads the argument omission fact recorded by Kotlin receiver call
  selection. It reports at the written name of the call.
- **Target**: The type `super` names in an unqualified call is the one
  candidate supertype `K07003` selects (`SPC-1580`), including the
  anonymous object's own supertypes when its body is the innermost
  receiver scope. A labeled access selects its named enclosing
  classifier; an access in a supertype list uses the enclosing receiver
  scope. With none or several candidates, nothing is reported here.
- **Arguments**: The same Kotlin argument mapper used by overload
  applicability identifies the filled parameters (SPC-0550). Named
  arguments fill their actual parameter, trailing lambdas fill the last
  parameter, and a `vararg` that gets no value counts as omitted.
- **Overloads**: Selection chooses the applicable declaration using the
  types and mapping of the arguments. One unambiguous recovery
  declaration can also report beside a missing required argument.
  Ambiguous calls and incomplete receiver hierarchies produce no finding
  from this check. A same-arity overload with incompatible parameter
  types cannot exclude an omission in the selected overload. There is no
  additional grouping or comparison of the overloads by HIR analysis. An
  abstract member call with omitted arguments reports beside K07005.
- **Compiler release**: a default that the called function inherits
  counts for a compiler from 2.1.20 on, and one it declares itself for
  every one (SPC-0180). The declared parameters or effective inherited
  parameters of the selected declaration supply the default facts.
- **Message template**:
  `"The 'super' call to '{0}' relies on default parameter values, which are not available through 'super'. Supply every argument explicitly."`
- **Counterpart**: `kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"]` in
  `kind.rs`.

### K13019 PrimaryConstructorDelegationCallExpected

- **Trigger**: A secondary constructor of a class with a primary
  constructor does not delegate to it with `this(...)`
  (`PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED`) (`REQ-6212`). A
  `super(...)` delegation is reported, in an enum class beside `K24003`.
- **Message template**:
  `"A secondary constructor of '{0}' must delegate to the primary constructor with 'this(...)'. Add the call."`
- **Counterpart**:
  `kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"]` in
  `kind.rs`.

### Conditions

The conditions of each rule (`REQ-9433`).

| Code     | Condition                                          | Kind      | What the fixture shows                                                                                                             |
| -------- | -------------------------------------------------- | --------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `K13001` | `self-cycle`                                       | fires     | a class that names itself                                                                                                          |
| `K13001` | `two-types`                                        | fires     | two types that name each other                                                                                                     |
| `K13001` | `longer-cycle`                                     | fires     | a cycle of three                                                                                                                   |
| `K13001` | `acyclic-chain`                                    | near-miss | a chain of supertypes                                                                                                              |
| `K13001` | `extends-cycle-member`                             | near-miss | a type that inherits from a cycle without being in it                                                                              |
| `K13001` | `unresolved-supertype`                             | unknown   | a chain that ends in an unresolved type                                                                                            |
| `K13001` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13001` | -                                                  | binary    | a compiled class cannot name the source declaration that would close a cycle                                                       |
| `K13001` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13001` | -                                                  | gate      | no supported language version changes the result                                                                                   |
| `K13002` | `class-initialized`                                | fires     | a constructor call in an interface's supertype list                                                                                |
| `K13002` | `final-class`                                      | fires     | a constructor call to a final class, reported as final as well                                                                     |
| `K13002` | `class-supertype-call`                             | near-miss | a class that calls its superclass constructor                                                                                      |
| `K13002` | `unresolved-supertype`                             | unknown   | an unresolved type that is initialized                                                                                             |
| `K13002` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13002` | -                                                  | binary    | the syntax alone decides; no declaration is read                                                                                   |
| `K13002` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13002` | -                                                  | gate      | no supported language version changes the result                                                                                   |
| `K13013` | `written-type`                                     | fires     | a nullable interface                                                                                                               |
| `K13013` | `constructor-call`                                 | fires     | a nullable superclass with a constructor call                                                                                      |
| `K13013` | `open-class`                                       | fires     | a nullable open class without a constructor call                                                                                   |
| `K13013` | `final-class`                                      | fires     | a nullable final class, reported as final as well                                                                                  |
| `K13013` | `nullable-type-argument`                           | near-miss | a nullable type argument                                                                                                           |
| `K13013` | `unresolved-supertype`                             | unknown   | a nullable unresolved type                                                                                                         |
| `K13013` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13013` | -                                                  | binary    | the syntax alone decides; no declaration is read                                                                                   |
| `K13013` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13013` | -                                                  | gate      | no supported language version changes the result                                                                                   |
| `K13014` | `object`                                           | fires     | an object                                                                                                                          |
| `K13014` | `companion-object`                                 | fires     | a companion object named through its class                                                                                         |
| `K13014` | `object-with-supertype`                            | near-miss | an object that implements an interface                                                                                             |
| `K13014` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13014` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13014` | `binary`                                           | binary    | objects of the standard library                                                                                                    |
| `K13014` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13015` | `type-parameter`                                   | fires     | the type parameter of a class and of an interface                                                                                  |
| `K13015` | `local-class-declared-later`                       | fires     | a type parameter whose local namesake is declared after the use                                                                    |
| `K13015` | `type-argument`                                    | near-miss | a type parameter as a type argument                                                                                                |
| `K13015` | `local-class`                                      | near-miss | a local class that hides the type parameter of its name                                                                            |
| `K13015` | `outer-name-in-nested-class`                       | near-miss | a nested class and a companion object name a type an outer parameter shares                                                        |
| `K13015` | `unresolved-supertype`                             | unknown   | an unresolved supertype of a generic class                                                                                         |
| `K13015` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13015` | -                                                  | binary    | a type parameter is declared by the source class itself                                                                            |
| `K13015` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13015` | -                                                  | gate      | no supported language version changes the result                                                                                   |
| `K13016` | `final-class`                                      | fires     | a class that is not `open`                                                                                                         |
| `K13016` | `enum-class`                                       | fires     | an enum class                                                                                                                      |
| `K13016` | `annotation-class`                                 | fires     | an annotation class                                                                                                                |
| `K13016` | `nullable`                                         | fires     | a nullable final class                                                                                                             |
| `K13016` | `initialized-in-interface`                         | fires     | a final class that an interface initializes                                                                                        |
| `K13016` | `java-class`                                       | fires     | a `final` Java source class                                                                                                        |
| `K13016` | `supertype-beside-nested-namesake`                 | fires     | an enum class that shares its name with an interface in the class body                                                             |
| `K13016` | `open-java-class`                                  | near-miss | open Java classes                                                                                                                  |
| `K13016` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13016` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13016` | `binary`                                           | binary    | final classes, an enum and an annotation from the JDK and the standard library                                                     |
| `K13016` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13016` | `supertype-beside-nested-namesake`                 | fires     | a supertype in a header sharing its name with a nested declaration                                                                 |
| `K13017` | `second-class`                                     | fires     | two open classes                                                                                                                   |
| `K13017` | `alias-of-any`                                     | fires     | `Any` after a class, and not an alias of it                                                                                        |
| `K13017` | `final-second-class`                               | fires     | a final second class, reported as final as well                                                                                    |
| `K13017` | `object`                                           | fires     | a class after an object                                                                                                            |
| `K13017` | `one-class-and-interfaces`                         | near-miss | one class beside interfaces                                                                                                        |
| `K13017` | `object-and-interface`                             | near-miss | an object beside an interface                                                                                                      |
| `K13017` | `unresolved-supertype`                             | unknown   | a class beside an unresolved supertype                                                                                             |
| `K13017` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13017` | `binary`                                           | binary    | a JDK class as the second class                                                                                                    |
| `K13017` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13018` | `interface-twice`                                  | fires     | an interface listed twice                                                                                                          |
| `K13018` | `class-twice`                                      | fires     | a class listed twice, which is a second class too                                                                                  |
| `K13018` | `type-alias`                                       | fires     | an interface and its type alias                                                                                                    |
| `K13018` | `distinct-interfaces`                              | near-miss | distinct interfaces, one also a type argument                                                                                      |
| `K13018` | `unresolved-supertype`                             | unknown   | an unresolved name listed twice                                                                                                    |
| `K13018` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13018` | `binary`                                           | binary    | `Runnable` under both of its names                                                                                                 |
| `K13018` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13003` | `no-such-member`                                   | fires     | an `override` of a name no supertype has                                                                                           |
| `K13003` | `other-signature`                                  | fires     | an overload of an inherited name with other parameters, arity or nullability                                                       |
| `K13003` | `same-erasure`                                     | fires     | parameter types that differ only in a type argument                                                                                |
| `K13003` | `package-private-member`                           | fires     | an `override` of a package-private member of another package                                                                       |
| `K13003` | `beside-outer-namesake`                            | fires     | a member of a nested class beside an outer namesake                                                                                |
| `K13003` | `nested-class`                                     | fires     | a member of a nested class named through a qualifier                                                                               |
| `K13003` | `no-supertype`                                     | fires     | an `override` in a class with no supertype                                                                                         |
| `K13003` | `near-miss`                                        | near-miss | overrides of substituted, defaulted and suspend members                                                                            |
| `K13003` | `same-package-member`                              | near-miss | near miss: an `override` of a package-private member of the same package                                                           |
| `K13003` | `overload-without-override`                        | near-miss | a function without `override` whose name matches an inherited one                                                                  |
| `K13003` | `any-members`                                      | near-miss | overrides of the members of `Any`                                                                                                  |
| `K13003` | `jar-supertypes`                                   | near-miss | overrides of JDK and standard library members                                                                                      |
| `K13003` | `type-parameter-bounds`                            | fires     | an override that differs in the bounds of a source or Java type parameter                                                          |
| `K13003` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13003` | `raw-java-supertype`                               | unknown   | a signature from a raw Java supertype                                                                                              |
| `K13003` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13003` | `binary`                                           | binary    | a member missing from a JDK class                                                                                                  |
| `K13003` | `binary-package-private`                           | binary    | a package-private method of a JDK class                                                                                            |
| `K13003` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13003` | `nullable-compute`                                 | fires     | An unconstrained map value parameter does not match the non-null computeIfPresent callback signature.                              |
| `K13003` | `nullable-merge`                                   | fires     | An unconstrained map value parameter does not match the non-null merge signature.                                                  |
| `K13003` | `readonly-remove`                                  | fires     | A read-only collection does not declare the mutable removeIf override.                                                             |
| `K13003` | `mapped-jvm-super-signatures`                      | fires     | A dropped, renamed or mutable-only JVM signature is absent from the mapped supertype scope.                                        |
| `K13004` | `final-member`                                     | fires     | an `override` of a member that is not `open`                                                                                       |
| `K13004` | `final-property`                                   | fires     | an `override` of a property that is not `open`                                                                                     |
| `K13004` | `java-final-member`                                | fires     | an `override` of a `final` Java method                                                                                             |
| `K13004` | `near-miss`                                        | near-miss | overrides of `open` and interface members                                                                                          |
| `K13004` | `open-java-member`                                 | near-miss | an `override` of an open Java method                                                                                               |
| `K13004` | `type-parameter-bounds`                            | fires     | a final overload that differs in the bound of its type parameter                                                                   |
| `K13004` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13004` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13004` | `binary`                                           | binary    | `Thread.join`, final in its class file                                                                                             |
| `K13004` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13005` | `abstract-member`                                  | fires     | an inherited abstract member left out                                                                                              |
| `K13005` | `same-erasure`                                     | fires     | an implementation whose type arguments differ                                                                                      |
| `K13005` | `invisible-abstract-member`                        | fires     | an abstract package-private member of another package                                                                              |
| `K13005` | `interface-first`                                  | fires     | an abstract member of an interface listed before the class                                                                         |
| `K13005` | `interface-last`                                   | fires     | an abstract member of an interface listed after the class                                                                          |
| `K13005` | `nested-class-with-a-member-namesake`              | fires     | a nested supertype that shares a name with a member                                                                                |
| `K13005` | `abstract-class-member`                            | fires     | an abstract function of an abstract class                                                                                          |
| `K13005` | `mapped-java-interface`                            | fires     | a Java interface that a Kotlin type maps to                                                                                        |
| `K13005` | `near-miss`                                        | near-miss | every abstract member implemented                                                                                                  |
| `K13005` | `package-private-implemented`                      | near-miss | near miss: a superclass implements the package-private member                                                                      |
| `K13005` | `default-method`                                   | near-miss | an interface member with a body                                                                                                    |
| `K13005` | `abstract-class`                                   | near-miss | an abstract class                                                                                                                  |
| `K13005` | `superclass-implements`                            | near-miss | a superclass that implements the interface member                                                                                  |
| `K13005` | `delegation`                                       | near-miss | implementation by delegation                                                                                                       |
| `K13005` | `abstract-delegating-base-subclass`                | near-miss | concrete subclasses of abstract `by`-delegating classes (including `equals(String)`)                                               |
| `K13005` | `inherited-delegated-map-and-generic-forwarding`   | near-miss | Concrete subclasses inherit a delegated map with an explicit entries override and interfaces delegated through generic forwarding. |
| `K13005` | `abstract-delegating-base-extra-abstract`          | fires     | a subclass of an abstract `by`-delegating base missing an unrelated abstract member                                                |
| `K13005` | `concrete-delegating-class-missing-abstract`       | fires     | a concrete `by`-delegating class missing an abstract member from another interface                                                 |
| `K13005` | `abstract-member-suppressed-by-kotlinc-file-name`  | near-miss | `@file:Suppress("abstract_member_not_implemented")` silences `K13005`                                                              |
| `K13005` | `abstract-member-suppressed-by-kotlinc-class-name` | fires     | class-scoped `@Suppress("ABSTRACT_MEMBER_NOT_IMPLEMENTED")` with an unsuppressed sibling                                           |
| `K13005` | `abstract-member-not-suppressed-by-code-or-all`    | fires     | `@Suppress("K13005")` and `@Suppress("all")` leave `K13005` visible                                                                |
| `K13005` | `abstract-class-member-implemented`                | near-miss | an implemented abstract member of a superclass                                                                                     |
| `K13005` | `mapped-supertypes`                                | near-miss | mapped and standard library supertypes                                                                                             |
| `K13005` | `jdk-supertypes`                                   | near-miss | abstract JDK and standard library types                                                                                            |
| `K13005` | `delegated-member`                                 | near-miss | a superclass delegates an interface with inherited members                                                                         |
| `K13005` | `beside-delegate`                                  | fires     | a member that no delegated interface has                                                                                           |
| `K13005` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13005` | `raw-java-supertype`                               | unknown   | an implementation for a raw Java supertype                                                                                         |
| `K13005` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13005` | `binary`                                           | binary    | a `Comparable` implementation left out                                                                                             |
| `K13005` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13006` | `class-and-interface`                              | fires     | a superclass and an interface implementation                                                                                       |
| `K13006` | `conflicting-delegates`                            | fires     | two `by` delegation clauses supplying the same signature without a direct override                                                 |
| `K13006` | `two-interfaces`                                   | fires     | an abstract and a default member of two interfaces                                                                                 |
| `K13006` | `two-implementations`                              | fires     | an abstract property beside one implementation                                                                                     |
| `K13006` | `two-defaults`                                     | fires     | two implemented members of two interfaces                                                                                          |
| `K13006` | `abstract-superclass-member`                       | fires     | two implementations beside an abstract superclass member                                                                           |
| `K13006` | `interface-gives-type-argument`                    | fires     | an interface that gives type arguments to an abstract and a default member                                                         |
| `K13006` | `near-miss`                                        | near-miss | a class that overrides the member of both supertypes                                                                               |
| `K13006` | `resolved-by-override`                             | near-miss | an `override` that settles two interfaces                                                                                          |
| `K13006` | `enum-class`                                       | near-miss | an enum class with two implementations                                                                                             |
| `K13006` | `left-to-subclass`                                 | near-miss | an abstract class with two implementations beside an abstract superclass member                                                    |
| `K13006` | `class-gives-type-argument`                        | near-miss | a class that gives type arguments to an abstract and a default member                                                              |
| `K13006` | `shared-base`                                      | near-miss | one member reached by two paths                                                                                                    |
| `K13006` | `java-shared-default-through-abstract-superclass`  | near-miss | Kotlin subclasses of nested Java abstract classes inherit one implementation of the common interface default.                      |
| `K13006` | `type-parameter-bounds`                            | near-miss | two overloads of one interface that differ in their bounds                                                                         |
| `K13006` | `beside-delegate`                                  | fires     | implementations of two interfaces, neither of them delegated                                                                       |
| `K13006` | `two-delegates`                                    | fires     | a member that two delegated interfaces have                                                                                        |
| `K13006` | `java-default`                                     | fires     | a superclass member beside a Java `default` method of the delegate                                                                 |
| `K13006` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13006` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13006` | `binary`                                           | binary    | a source default beside `Runnable.run`                                                                                             |
| `K13006` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13007` | `return-type`                                      | fires     | a return type that is no subtype                                                                                                   |
| `K13007` | `any-member`                                       | fires     | the return types of `equals`, `hashCode` and `toString`                                                                            |
| `K13007` | `block-body-unit`                                  | fires     | a block body with no declared type, which returns `Unit`                                                                           |
| `K13007` | `near-miss`                                        | near-miss | covariant return types                                                                                                             |
| `K13007` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13007` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13007` | `binary`                                           | binary    | `Runnable.run` returning `Int`                                                                                                     |
| `K13007` | `binary-mapped-arguments`                          | binary    | Java collection returns with fitting and unfitting type arguments                                                                  |
| `K13007` | `java-generic-method-return`                       | fires     | nullable Kotlin return over a Java generic method returning `T`                                                                    |
| `K13007` | `delegated-member`                                 | fires     | a return type wider than that of a member the superclass delegates                                                                 |
| `K13007` | `java-type-parameter`                              | near-miss | a nullable result where the Java method returns its `T`                                                                            |
| `K13007` | `recovery`                                         | recovery  | one report, with the later classes still read                                                                                      |
| `K13008` | `var-narrowed`                                     | fires     | a `var` whose type is narrowed                                                                                                     |
| `K13008` | `property-type`                                    | fires     | a property type that is no subtype                                                                                                 |
| `K13008` | `near-miss`                                        | near-miss | a `val` whose type is narrowed                                                                                                     |
| `K13008` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13008` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13008` | `binary`                                           | binary    | `Throwable.message` given another type                                                                                             |
| `K13008` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13009` | `body-property`                                    | fires     | an `override val` in the body over a `var`                                                                                         |
| `K13009` | `constructor-property`                             | fires     | an `override val` in the primary constructor                                                                                       |
| `K13009` | `near-miss`                                        | near-miss | an `override var` over a `val`                                                                                                     |
| `K13009` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13009` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13009` | -                                                  | binary    | neither the JDK nor the standard library declares a `var` a subclass can override                                                  |
| `K13009` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13009` | -                                                  | gate      | no supported language version changes the result                                                                                   |
| `K13010` | `suspend-over-plain`                               | fires     | a `suspend` override of a plain function                                                                                           |
| `K13010` | `plain-over-suspend`                               | fires     | a plain override of a `suspend` function                                                                                           |
| `K13010` | `near-miss`                                        | near-miss | matching `suspend` modifiers                                                                                                       |
| `K13010` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13010` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13010` | `binary`                                           | binary    | a `suspend` override of `Runnable.run`                                                                                             |
| `K13010` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13011` | `class-member`                                     | fires     | a default restated in a class                                                                                                      |
| `K13011` | `interface-member`                                 | fires     | a default added to an interface member                                                                                             |
| `K13011` | `object-literal`                                   | fires     | a default in an object literal                                                                                                     |
| `K13011` | `no-override`                                      | near-miss | a default on a function without `override`                                                                                         |
| `K13011` | `override-without-default`                         | near-miss | an `override` with no default                                                                                                      |
| `K13011` | `overrides-nothing`                                | near-miss | an `override` that overrides nothing, which `K13003` reports                                                                       |
| `K13011` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13011` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13011` | `binary`                                           | binary    | a default on an `override` of `Comparator.compare`                                                                                 |
| `K13011` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13012` | `omitted-default`                                  | fires     | a `super` call that leaves a defaulted argument out                                                                                |
| `K13012` | `past-inherited-abstract`                          | fires     | a default behind a superclass that only inherits the member as abstract                                                            |
| `K13012` | `trailing-lambda`                                  | fires     | a default left out before a trailing lambda                                                                                        |
| `K13012` | `named-omitted-default`                            | fires     | a named argument that still leaves a defaulted parameter out                                                                       |
| `K13012` | `overloads-with-defaults`                          | fires     | two overloads of different parameter counts that both take the call with defaults                                                  |
| `K13012` | `missing-argument`                                 | fires     | a required argument left out of a method that has a default                                                                        |
| `K13012` | `empty-vararg`                                     | fires     | a `vararg` that gets no value beside a parameter with a default                                                                    |
| `K13012` | `near-miss`                                        | near-miss | a `super` call that passes every argument                                                                                          |
| `K13012` | `trailing-lambda-fills-last`                       | near-miss | a trailing lambda that fills the last parameter                                                                                    |
| `K13012` | `named-arguments`                                  | near-miss | every argument passed by name                                                                                                      |
| `K13012` | `ambiguous-supertype`                              | near-miss | two candidate supertypes, which `K07003` reports                                                                                   |
| `K13012` | `exact-arity-overload`                             | near-miss | an applicable overload that takes exactly the arguments given                                                                      |
| `K13012` | `selected-overload`                                | fires     | an incompatible same-arity overload cannot hide the selected method's omitted default                                              |
| `K13012` | `overload-of-argument-type`                        | near-miss | an overload that only the type of the argument selects                                                                             |
| `K13012` | `missing-argument-without-default`                 | near-miss | a required argument left out of a method without a default                                                                         |
| `K13012` | `vararg-without-default`                           | near-miss | an empty `vararg` of a method without a default                                                                                    |
| `K13012` | `filled-vararg`                                    | near-miss | a `vararg` that gets a value                                                                                                       |
| `K13012` | `unresolved-supertype`                             | unknown   | an unresolved supertype                                                                                                            |
| `K13012` | -                                                  | gate      | Compiler 2.1.20 includes defaults inherited from overridden functions.                                                             |
| `K13012` | `binary`                                           | binary    | `Random.nextBytes`, selected among its overloads                                                                                   |
| `K13012` | `recovery`                                         | recovery  | one report, with the later members still read                                                                                      |
| `K13012` | `own-default`                                      | fires     | a default the called function declares, for a compiler before 2.1.20                                                               |
| `K13019` | `no-delegation`                                    | fires     | a secondary constructor with no delegation call                                                                                    |
| `K13019` | `super-delegation`                                 | fires     | a `super` delegation                                                                                                               |
| `K13019` | `enum-no-delegation`                               | fires     | an enum constructor with no delegation call                                                                                        |
| `K13019` | `enum-super-delegation`                            | fires     | an enum `super` delegation, reported beside `K24003`                                                                               |
| `K13019` | `this-delegation`                                  | near-miss | a `this` delegation                                                                                                                |
| `K13019` | `no-primary-constructor`                           | near-miss | a `super` delegation in a class with no primary constructor                                                                        |
| `K13019` | `unresolved-supertype`                             | unknown   | a `this` delegation under an unresolved superclass                                                                                 |
| `K13019` | -                                                  | gate      | no language version changes the result                                                                                             |
| `K13019` | -                                                  | binary    | the syntax alone decides; no declaration is read                                                                                   |
| `K13019` | `recovery`                                         | recovery  | one report, with the later declarations still checked                                                                              |
| `K13019` | -                                                  | gate      | no supported language version changes the result                                                                                   |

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
