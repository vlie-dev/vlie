---
id: SPC-1640
artifact: spec
status: live
revised: 2026-12-19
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
  the resolved item tree and CST ranges; `K13011` runs in `vlie-parser`
  as a syntax-analysis rule over the CST.
- `K13001`, `K13002` and `K13013`–`K13018` depend only on supertype
  resolution and the resolved declaration's kind and modifiers.
  `K13003`–`K13010` and `K13012` inspect the member model built from
  resolved source declarations and stay silent whenever a supertype is
  opaque (unresolved or not a readable source declaration). This follows
  the cross-theme Kotlin sound-subset policy (`SPC-1500`), preferring
  under-reporting over false positives on valid Kotlin code; widen these
  skip conditions only once classpath member tables, module identity,
  constant evaluation, and full K2/HIR signature checks make the skipped
  cases decidable with zero false positives against `kotlinc` corpora.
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

## Behaviour

Every descriptor in theme `13` has severity `Error`.

| Code     | Name                                        | Severity | Counterpart                                                                                                                                                                           | Stage                                              | Fixtures |
| -------- | ------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- | -------- |
| `K13001` | `KCyclicInheritance`                        | Error    | `kotlinc["CYCLIC_INHERITANCE_HIERARCHY"]`                                                                                                                                             | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 3        |
| `K13002` | `KSupertypeInitializedInInterface`          | Error    | `kotlinc["SUPERTYPE_INITIALIZED_IN_INTERFACE"]`                                                                                                                                       | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13013` | `KNullableSupertype`                        | Error    | `kotlinc["NULLABLE_SUPERTYPE"]`                                                                                                                                                       | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13014` | `KSingletonInSupertype`                     | Error    | `kotlinc["SINGLETON_IN_SUPERTYPE"]`                                                                                                                                                   | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13015` | `KSupertypeNotAClassOrInterface`            | Error    | `kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"]`                                                                                                                                       | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13016` | `KFinalSupertype`                           | Error    | `kotlinc["FINAL_SUPERTYPE"]`                                                                                                                                                          | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 2        |
| `K13017` | `KManyClassesInSupertypeList`               | Error    | `kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"]`                                                                                                                                           | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13018` | `KSupertypeAppearsTwice`                    | Error    | `kotlinc["SUPERTYPE_APPEARS_TWICE"]`                                                                                                                                                  | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13003` | `KNothingToOverride`                        | Error    | `kotlinc["NOTHING_TO_OVERRIDE"]`                                                                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 2        |
| `K13004` | `KOverridingFinalMember`                    | Error    | `kotlinc["OVERRIDING_FINAL_MEMBER"]`                                                                                                                                                  | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 3        |
| `K13005` | `KAbstractMemberNotImplemented`             | Error    | `kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"]`  | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 2        |
| `K13006` | `KInheritedMemberConflict`                  | Error    | `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"]` | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13007` | `KOverrideReturnTypeMismatch`               | Error    | `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                                                         | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 2        |
| `K13008` | `KOverridePropertyTypeMismatch`             | Error    | `kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"]`                                                                                                      | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13009` | `KVarOverriddenByVal`                       | Error    | `kotlinc["VAR_OVERRIDDEN_BY_VAL"]`                                                                                                                                                    | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13010` | `KSuspendOverrideMismatch`                  | Error    | `kotlinc["NON_SUSPEND_OVERRIDDEN_BY_SUSPEND", "SUSPEND_OVERRIDDEN_BY_NON_SUSPEND"]`                                                                                                   | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 2        |
| `K13011` | `KDefaultValueInOverride`                   | Error    | `kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"]`                                                                                                                                    | `vlie-parser` (`analysis/kotlin/function.rs`)      | 2        |
| `K13012` | `KSuperCallWithDefaultParameters`           | Error    | `kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"]`                                                                                                                                       | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 1        |
| `K13019` | `KPrimaryConstructorDelegationCallExpected` | Error    | `kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"]`                                                                                                                             | `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 3        |

### K13001 CyclicInheritance

- **Trigger:** `KotlinCyclicInheritanceCheck` visits `KT_CLASS_DECL` and
  `KT_OBJECT_DECL`, resolves the declaration's `TypeId`, and runs a
  bounded iterative traversal over its supertype closure
  (`resolve_type_ref_in_class`, with a visited set and
  `MAX_SUPERTYPE_NODES` budget). A supertype resolving back to the
  starting declaration fires the diagnostic; an unresolved supertype
  ends that branch. (REQ-6201)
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

- **Trigger:** `KotlinNothingToOverrideCheck` collects every function
  and property name across a class's transitive supertype closure and
  fires when a direct-body `override` member's name is absent. Matching
  is by name only; `equals`, `hashCode`, and `toString` from
  `kotlin.Any` are allow-listed; any opaque supertype silences the
  check. (REQ-6203)
- **Design boundary:** Matching by name alone (ignoring parameter
  signatures) is a deliberate soundness trade-off so a super member
  differing only in signature suppresses `K13003` rather than emitting a
  false overrides-nothing where `kotlinc` reports a signature-level
  mismatch. Consequently, an override whose name matches only a
  differently shaped super member (such as `override fun f` against
  `open fun f(x: Int)`) receives no `K13003`. Move from name-only to
  signature-level matching once full substituted and classpath
  signature-level override checks prevent false positives, or if corpus
  evidence shows misspelled or mis-shaped overrides going unreported
  because of a same-named overload.
- **Message:**
  `"'{0}' overrides nothing: no supertype declares a member with this name. Remove 'override', or correct the name to match a super member."`
- **Compiler reference:** `kotlinc["NOTHING_TO_OVERRIDE"]`.

### K13004 OverridingFinalMember

- **Trigger:** `KotlinOverridingFinalMemberCheck` matches `override`
  functions by name and erased parameter signature (`params_match`) and
  `override` properties by name across the supertype closure. It fires
  only when every matching super member is a readable `final` class
  member. A member that is `open`, `abstract`, itself an `override`,
  declared in an interface, or declared in a Java class without `final`
  is overridable; any unresolved or non-source supertype counts as
  overridable and suppresses the check. (REQ-6204)
- **Message:**
  `"'{0}' in '{1}' is final and cannot be overridden. Mark the super member 'open', or remove 'override'."`
- **Compiler reference:** `kotlinc["OVERRIDING_FINAL_MEMBER"]`.

### K13005 AbstractMemberNotImplemented

- **Trigger:** For a plain concrete `class` (exempting `abstract`,
  `sealed`, and `expect` classes, interfaces, enums, objects, annotation
  classes, and classes using `by` interface delegation),
  `KotlinAbstractMemberNotImplementedCheck` walks the supertype closure
  once, collecting abstract requirements (including bodiless interface
  methods) and concrete implementations keyed by function name and arity
  or property name, and reports the first unimplemented requirement. Any
  opaque supertype silences the check. (REQ-6205)
- **Message:**
  `"Class '{0}' is not abstract and does not implement abstract member '{1}'. Implement it, or mark '{0}' abstract."`
- **Compiler reference:**
  `kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"]`.

### K13006 InheritedMemberConflict

- **Trigger:** `KotlinInheritedMemberConflictCheck` finds two unrelated
  direct supertypes (neither in the other's supertype closure) that each
  directly declare a concrete member with the same key (function name
  and arity, or property name; an interface property without a getter is
  abstract) when the class declares no member with that key. It stays
  silent on any opaque supertype, on `by` interface delegation, and when
  the class overrides the member. (REQ-6206)
- **Message:**
  `"Class '{0}' inherits conflicting members named '{1}' from unrelated supertypes. Override '{1}' to disambiguate."`
- **Compiler reference:**
  `kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"]`.

### K13007 OverrideReturnTypeMismatch

- **Trigger:** `KotlinOverrideReturnTypeMismatchCheck` resolves an
  `override` method's explicit return type and every same-name,
  same-arity super method's explicit return type to `TypeId`s and fires
  when the override's return type is not a subtype (`SubtypeChecker`) of
  any candidate. Nullability and generic arguments are not compared;
  inferred or unresolvable return types are skipped; any opaque
  supertype silences the check. (REQ-6207)
- **Message:**
  `"Return type of '{0}' is not a subtype of the overridden member's return type. Make it conform to the overridden member."`
- **Compiler reference:** `kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"]`.

### K13008 OverridePropertyTypeMismatch

- **Trigger:** `KotlinOverridePropertyTypeMismatchCheck` resolves an
  `override` property's explicit type and every same-named super
  property's explicit type to `TypeId`s and fires when the override's
  type is not a subtype (`SubtypeChecker`) of any candidate. Nullability
  and generic arguments are not compared, inferred or unresolvable types
  are skipped, and any opaque supertype silences the check. (REQ-6208)
- **Message:**
  `"Type of override property '{0}' is not a subtype of the overridden property's type. Make it conform to the overridden property."`
- **Compiler reference:**
  `kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"]`.

### K13009 VarOverriddenByVal

- **Trigger:** `KotlinVarOverriddenByValCheck` flags an `override val`
  property whose name matches a `var` property anywhere in the class's
  readable source supertype closure; unreadable supertypes are skipped.
  (REQ-6209)
- **Message:**
  `"'val' property '{0}' cannot override a 'var' property. Declare '{0}' as 'var', or change the supertype member to 'val'."`
- **Compiler reference:** `kotlinc["VAR_OVERRIDDEN_BY_VAL"]`.

### K13010 SuspendOverrideMismatch

- **Trigger:** `KotlinSuspendOverrideMismatchCheck` matches `override`
  methods to same-name, same-arity super methods and fires when the
  override's `suspend` modifier disagrees with every candidate; any
  opaque supertype silences the check. (REQ-6210)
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
  (`SUPER_CALL_WITH_DEFAULT_PARAMETERS`) (`REQ-6212`).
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

## Failure paths

- `K13001`: the supertype traversal stops at `MAX_SUPERTYPE_NODES`,
  reports once per declaration participating in the cycle, and treats
  the cyclic edge as `Any`/`TypeKind::Error`.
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
