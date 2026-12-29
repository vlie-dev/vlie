---
id: SPC-1650
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6251,
    REQ-6252,
    REQ-6253,
    REQ-6254,
    REQ-6255,
    REQ-6256,
    REQ-6257,
    REQ-6258,
    REQ-6259,
    REQ-6260,
    REQ-6261,
    REQ-6262,
    REQ-6263,
    REQ-6264,
    REQ-6265,
    REQ-6266,
    REQ-6267,
    REQ-6268,
    REQ-6269,
    REQ-6270,
    REQ-6271,
    REQ-6272,
    REQ-6273,
    REQ-6274,
    REQ-6275,
    REQ-6276,
    REQ-6277,
    REQ-6278,
    REQ-6279,
    REQ-6280,
    REQ-6281,
    REQ-6282,
    REQ-6283,
    REQ-6284,
    REQ-6285,
    REQ-6286,
  ]
---

# Kotlin class-kind diagnostics (theme 14)

## Status

- **Implemented codes:** 37 descriptors in
  `crates/vlie-common/src/diagnostics/kind.rs` (`K14001`–`K14037`), all
  `Error` with `Counterpart::Kotlinc`. All 37 are actively emitted; 33
  are covered by 162 gold fixtures under
  `tests/diagnostics/kotlin/14-class-kind-semantics/` (84 emitting a
  theme-14 code, 3 emitting only K06001 and 75 clean), while
  `K14001`–`K14004` have 0 theme-14 gold fixtures.
- **Emitting crates:**
- `vlie-parser`
  (`crates/vlie-parser/src/analysis/kotlin/class_object.rs`): 25
  syntax-analysis codes (`K14001`–`K14017`, `K14019`–`K14024`, `K14027`,
  `K14037`).
- `vlie-analysis`
  (`crates/vlie-analysis/src/semantic/kotlin/inheritance.rs`): 9
  semantic-analysis checks (`K14007` inherited-member facet, `K14018`,
  `K14025`, `K14026`, `K14028`, `K14029`, `K14033`, `K14034`, `K14036`).
- `vlie-infer` (`crates/vlie-infer/src/walk/flow.rs` and `walk/call.rs`,
  `walk/callable_ref.rs`): 4 inference codes (`K14030`, `K14031`,
  `K14032`, `K14035`).

## Scope

Theme `14` covers rules that depend on a Kotlin declaration's class
kind: `data`, `value`/inline, `enum`, `annotation`, `object`,
`interface`, `fun interface`, and `sealed`, along with companion and
constructor shape. It holds 37 implemented codes (`K14001`–`K14037`).

## Boundary

- Structural checks run in `vlie-parser` over the CST; model-level
  supertype, recursion, and inherited-member checks run in
  `vlie-analysis` over the resolved item tree; enum comparison and
  instantiation checks (`K14030`, `K14031`, `K14032`, `K14035`) emit
  during the `vlie-infer` walk.
- **Sound-subset boundary:** Following `SPC-1500`'s catalog-wide
  sound-subset policy (preferring under-reporting over false positives
  on valid compiling Kotlin code), model-level class-kind checks stay
  silent on unresolved or opaque supertypes, unresolved or unsupported
  callees, or unassigned modules (detailed per code below). Theme `14`
  widens these sound subsets only when shared semantic
  infrastructure—classpath member tables, module identity, constant
  evaluation, and full K2/HIR checks—makes the skipped cases decidable
  and corpus comparison against `kotlinc` introduces zero false
  positives.
- `K14018`, `K14026`, `K14028`, and `K14036` share
  `KotlinSupertypeListVisitor` with `K13002` and `K13013`–`K13018`
  (`SPC-1640`) on `KT_SUPER_TYPE_LIST`. Final-class supertypes route to
  `K13016` before the enum/value-class checks run so each invalid
  supertype edge emits one diagnostic.
- Hand-offs to other themes:
- Multiple `vararg` parameters on constructors or functions: `K02023`
  (`SPC-1530`).
- `when` exhaustiveness over sealed hierarchies: theme `22`
  (`SPC-1730`).
- `fun interface` language-version gate: `K27003` (`SPC-1780`).
- Object and enum type-parameter placement (`K14014`, `K14008`) lives in
  this theme rather than theme `09`.

## Behaviour

Every descriptor in theme `14` has severity `Error`. The `Fixtures`
column counts theme-14 gold fixtures whose `.gold` output emits that
code.

| Code     | Name                                            | Severity | Counterpart                                                                                                                                           | Stage                                                                                 | Fixtures |
| -------- | ----------------------------------------------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- | -------- |
| `K14001` | `KMultipleCompanionObjects`                     | Error    | `kotlinc["MANY_COMPANION_OBJECTS"]`                                                                                                                   | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 0        |
| `K14002` | `KCompanionObjectInInvalidContext`              | Error    | `kotlinc["WRONG_MODIFIER_CONTAINING_DECLARATION", "NESTED_CLASS_NOT_ALLOWED"]`                                                                        | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 0        |
| `K14003` | `KAbstractOrOpenModifierOnEnum`                 | Error    | `kotlinc["WRONG_MODIFIER_TARGET"]`                                                                                                                    | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 0        |
| `K14004` | `KDataClassWithoutPrimaryConstructor`           | Error    | `kotlinc["DATA_CLASS_WITHOUT_PARAMETERS"]`                                                                                                            | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 0        |
| `K14005` | `KConstructorInObjectOrInterface`               | Error    | `kotlinc["CONSTRUCTOR_IN_OBJECT", "CONSTRUCTOR_IN_INTERFACE"]`                                                                                        | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 6        |
| `K14006` | `KDataClassInvalidParameter`                    | Error    | `kotlinc["DATA_CLASS_NOT_PROPERTY_PARAMETER", "DATA_CLASS_VARARG_PARAMETER"]`                                                                         | `vlie-parser` (`analysis/kotlin/class_object/data_class.rs`)                          | 2        |
| `K14007` | `KFunInterfaceInvalidMembers`                   | Error    | `kotlinc["FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS"]`                                                                                            | `vlie-parser` (`class_object.rs`), `vlie-analysis` (`semantic/kotlin/inheritance.rs`) | 6        |
| `K14008` | `KTypeParametersInEnum`                         | Error    | `kotlinc["TYPE_PARAMETERS_IN_ENUM"]`                                                                                                                  | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 1        |
| `K14009` | `KAnnotationClassMember`                        | Error    | `kotlinc["ANNOTATION_CLASS_MEMBER"]`                                                                                                                  | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 1        |
| `K14010` | `KValueClassInvalidParameters`                  | Error    | `kotlinc["INLINE_CLASS_CONSTRUCTOR_WRONG_PARAMETERS_SIZE", "VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER", "VALUE_CLASS_EMPTY_CONSTRUCTOR"]` | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 5        |
| `K14011` | `KNonPrivateConstructorInEnum`                  | Error    | `kotlinc["NON_PRIVATE_CONSTRUCTOR_IN_ENUM"]`                                                                                                          | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 1        |
| `K14012` | `KAnnotationClassSupertype`                     | Error    | `kotlinc["SUPERTYPES_FOR_ANNOTATION_CLASS"]`                                                                                                          | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14013` | `KNonPrivateOrProtectedConstructorInSealed`     | Error    | `kotlinc["NON_PRIVATE_OR_PROTECTED_CONSTRUCTOR_IN_SEALED"]`                                                                                           | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 3        |
| `K14014` | `KTypeParametersInObject`                       | Error    | `kotlinc["TYPE_PARAMETERS_IN_OBJECT"]`                                                                                                                | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14015` | `KFunInterfaceAbstractProperty`                 | Error    | `kotlinc["FUN_INTERFACE_CANNOT_HAVE_ABSTRACT_PROPERTIES"]`                                                                                            | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14016` | `KFunInterfaceAbstractMethodWithTypeParameters` | Error    | `kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_TYPE_PARAMETERS"]`                                                                                       | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14017` | `KFunInterfaceAbstractMethodWithDefaultValue`   | Error    | `kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_DEFAULT_VALUE"]`                                                                                         | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 1        |
| `K14018` | `KClassInSupertypeForEnum`                      | Error    | `kotlinc["CLASS_IN_SUPERTYPE_FOR_ENUM"]`                                                                                                              | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 2        |
| `K14019` | `KLocalAnnotationClass`                         | Error    | `kotlinc["LOCAL_ANNOTATION_CLASS_ERROR"]`                                                                                                             | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 3        |
| `K14020` | `KLocalValueClass`                              | Error    | `kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"]`                                                                                                                | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 4        |
| `K14021` | `KDataClassOwnMemberConflict`                   | Error    | `kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"]`                                                                                                             | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14022` | `KValueClassNotFinal`                           | Error    | `kotlinc["VALUE_CLASS_NOT_FINAL"]`                                                                                                                    | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 3        |
| `K14023` | `KInnerValueClass`                              | Error    | `kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"]`                                                                                                                | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14024` | `KValueClassBackingField`                       | Error    | `kotlinc["PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS"]`                                                                                           | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14037` | `KValueClassDelegatedProperty`                  | Error    | `kotlinc["DELEGATED_PROPERTY_INSIDE_VALUE_CLASS"]`                                                                                                    | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 2        |
| `K14025` | `KValueClassRecursiveContainment`               | Error    | `kotlinc["VALUE_CLASS_CANNOT_BE_RECURSIVE"]`                                                                                                          | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 3        |
| `K14026` | `KValueClassIllegalSupertype`                   | Error    | `kotlinc["VALUE_CLASS_CANNOT_EXTEND_CLASSES"]`                                                                                                        | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 3        |
| `K14027` | `KEnumEntryConstructorArityMismatch`            | Error    | `kotlinc["NO_VALUE_FOR_PARAMETER", "TOO_MANY_ARGUMENTS"]`                                                                                             | `vlie-parser` (`analysis/kotlin/class_object.rs`)                                     | 3        |
| `K14028` | `KSealedInheritorInDifferentPackage`            | Error    | `kotlinc["SEALED_INHERITOR_IN_DIFFERENT_PACKAGE"]`                                                                                                    | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 1        |
| `K14029` | `KSealedSupertypeInLocalClass`                  | Error    | `kotlinc["SEALED_SUPERTYPE_IN_LOCAL_CLASS"]`                                                                                                          | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 2        |
| `K14030` | `KIncompatibleEnumComparison`                   | Error    | `kotlinc["INCOMPATIBLE_ENUM_COMPARISON_ERROR", "EQUALITY_NOT_APPLICABLE"]`                                                                            | `vlie-infer` (`walk/flow.rs`)                                                         | 4        |
| `K14031` | `KAbstractClassInstantiated`                    | Error    | `kotlinc["CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS"]`                                                                                                   | `vlie-infer` (`walk/call.rs`, `walk/callable_ref.rs`)                                 | 4        |
| `K14032` | `KSealedClassInstantiated`                      | Error    | `kotlinc["SEALED_CLASS_CONSTRUCTOR_CALL"]`                                                                                                            | `vlie-infer` (`walk/call.rs`, `walk/callable_ref.rs`)                                 | 4        |
| `K14033` | `KDataClassInheritedMemberConflict`             | Error    | `kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"]`                                                                                                             | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 3        |
| `K14034` | `KDataClassCopyOverrideDefaultValues`           | Error    | `kotlinc["DATA_CLASS_OVERRIDE_DEFAULT_VALUES"]`                                                                                                       | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 2        |
| `K14035` | `KObjectOrInterfaceInstantiated`                | Error    | `kotlinc["INTERFACE_AS_FUNCTION", "FUNCTION_EXPECTED"]`                                                                                               | `vlie-infer` (`walk/call.rs`)                                                         | 3        |
| `K14036` | `KSealedInheritorInDifferentModule`             | Error    | `kotlinc["SEALED_INHERITOR_IN_DIFFERENT_MODULE"]`                                                                                                     | `vlie-analysis` (`semantic/kotlin/inheritance.rs`)                                    | 1        |

### Companion, object, and constructor shape (syntax analysis)

- **K14001 MultipleCompanionObjects:** `MultipleCompanionObjects` on
  `KT_CLASS_BODY` records the first `KT_OBJECT_DECL` with `companion`
  and flags each subsequent one. Message:
  `"A class can have at most one companion object. Merge the members into one, or remove the extra 'companion object'."`
  FIR: `MANY_COMPANION_OBJECTS`. (REQ-6251)
- **K14002 CompanionObjectInInvalidContext:** `ObjectDeclCheck` allows a
  `companion` object only when its parent is a `KT_CLASS_BODY` owned by
  a `KT_CLASS_DECL` (class, enum, interface, or annotation class);
  file-level, function-local, and object-body companions are flagged
  regardless of target version. Message:
  `"A 'companion object' is only allowed inside a class, enum class, interface, or annotation class. Move it into a class body, or remove it."`
  (REQ-6252)
- **K14005 ConstructorInObjectOrInterface:** A
  `KT_SECONDARY_CONSTRUCTOR` or `KT_PRIMARY_CONSTRUCTOR` whose owner is
  a `KT_OBJECT_DECL` (including a companion) or an interface
  `KT_CLASS_DECL`. Message:
  `"An 'object' or 'interface' cannot declare a constructor. Remove the constructor."`
  FIR: `CONSTRUCTOR_IN_OBJECT`, `CONSTRUCTOR_IN_INTERFACE`. (REQ-6255)
- **K14014 TypeParametersInObject:** A named or companion
  `KT_OBJECT_DECL` with a direct `KT_TYPE_PARAM_LIST`; object
  expressions and supertype type arguments are excluded. Message:
  `"An 'object' cannot declare type parameters. Convert it to a 'class', or remove them."`
  FIR: `TYPE_PARAMETERS_IN_OBJECT`. (REQ-6264)

### Enum rules

- **K14003 AbstractOrOpenModifierOnEnum:** `ClassDeclCheck` detects
  `enum` (`is_enum_class`) combined with `abstract` or `open`
  (`has_abstract_or_open`) on one class. Stage: syntax analysis.
  Message:
  `"An 'enum class' is always implicitly final and cannot be marked 'abstract' or 'open'. Remove the modifier."`
  (REQ-6253)
- **K14008 TypeParametersInEnum:** An `enum` `KT_CLASS_DECL` with a
  `KT_TYPE_PARAM_LIST`. Stage: syntax analysis. Message:
  `"An 'enum class' cannot declare type parameters. Remove them."` FIR:
  `TYPE_PARAMETERS_IN_ENUM`. (REQ-6258)
- **K14011 NonPrivateConstructorInEnum:** An enum primary or secondary
  constructor carrying `public`, `protected`, or `internal`. Stage:
  syntax analysis. Message:
  `"An enum constructor is implicitly private and cannot carry a visibility modifier. Remove it."`
  FIR: `NON_PRIVATE_CONSTRUCTOR_IN_ENUM`. (REQ-6261)
- **K14018 ClassInSupertypeForEnum:** An enum's supertype resolves to an
  extendable `DeclKind::Class`; unresolved or opaque supertypes suppress
  the check. Stage: semantic analysis. Message:
  `"An 'enum class' cannot extend a class '{0}'. Enums implicitly extend 'kotlin.Enum'; they may only implement interfaces."`
  FIR: `CLASS_IN_SUPERTYPE_FOR_ENUM`. (REQ-6268)
- **K14027 EnumEntryConstructorArityMismatch:** For any `enum class`
  where no constructor (primary or secondary) has a `vararg` parameter —
  using the implicit zero-argument constructor `[0, 0]` when neither
  primary nor secondary constructors are declared — an entry's argument
  count (0 for a bare entry) falls outside `[min, max]` (parameters
  without defaults through total parameters) for every constructor on
  the enum. Entries with spread or lambda arguments are skipped. Stage:
  syntax analysis. Message:
  `"Enum entry '{0}' passes {1} argument(s), but '{2}''s constructor requires {3}."`
  FIR: `TOO_MANY_ARGUMENTS`, `NO_VALUE_FOR_PARAMETER`. (REQ-6277)
- **K14030 IncompatibleEnumComparison:**
  `check_incompatible_enum_comparison` in the Kotlin arm of
  `binary_op_combine` (`walk::flow`) for `==`/`!=` finds both operands
  `Applied` with `DeclKind::Enum` and neither a subtype of the other per
  `SubtypeChecker`; a shared interface does not suppress it. Stage:
  inference. Message:
  `"Comparing incompatible enum types '{0}' and '{1}' is always 'false'. Compare values of the same enum type."`
  (REQ-6280)
- **Java boundary and rationale:** Java's general reference-type
  `check_incomparable` (`J08005`) remains inert for Kotlin because
  Kotlin `==`/`!=` desugars to `.equals(...)` on `Any?`. Each
  `enum class` is a closed, disjoint value domain regardless of any
  shared interface, so `kotlinc` special-cases unrelated enum
  comparisons even where general reference equality stays valid.
- **Non-firing boundary:** Comparing an enum to itself, to `null`, or to
  a non-enum type, as well as comparing unrelated non-enum classes, is
  unaffected by `K14030`. Other incompatible Kotlin equalities—such as
  unrelated final or sealed classes, mismatched primitives, and
  `===`/`!==` identity comparisons—are outside `K14030`.

### Data class rules

- **K14004 DataClassWithoutPrimaryConstructor:** A `data` class lacking
  a `KT_PRIMARY_CONSTRUCTOR` with at least one `KT_CLASS_PARAM`. Stage:
  syntax analysis. Message:
  `"A 'data class' requires a primary constructor with at least one parameter, e.g. 'data class Foo(val x: Int)'. Add one, or drop 'data'."`
  FIR: `DATA_CLASS_WITHOUT_PARAMETERS`. (REQ-6254)
- **K14006 DataClassInvalidParameter:** Each primary-constructor
  `KT_CLASS_PARAM` of a `data class` carrying `vararg` or lacking
  `KT_VAL_KW`/`KT_VAR_KW`, flagged at its name. A comma in the parameter
  list that stands where a parameter is expected is flagged too, on the
  comma and with an empty name, as kotlinc does. Stage: syntax analysis.
  Message:
  `"A 'data class' primary-constructor parameter '{0}' must be a 'val'/'var' property and cannot be 'vararg'. Make it a property."`
  FIR: `DATA_CLASS_VARARG_PARAMETER`,
  `DATA_CLASS_NOT_PROPERTY_PARAMETER`. (REQ-6256)
- **K14021 DataClassOwnMemberConflict:** In a `data class` with `N`
  primary-constructor parameters, a non-extension own-body
  `componentI()` (positive base-10 integer `1 <= I <= N` without leading
  zeros, excluding names such as `component01`) with 0 parameters or a
  non-extension `copy(...)` with `N` parameters whose written parameter
  types match the primary constructor's parameters. A `vararg` parameter
  differs from an ordinary parameter of its element type. Overloads with
  a different arity or parameter types (such as `fun copy()` or
  `fun component1(extra: Int)`) are accepted. Stage: syntax analysis.
  Message:
  `"A 'data class' cannot declare '{0}' with the same signature as the compiler-generated member. Remove or rename '{0}', or drop 'data'."`
  FIR: `CONFLICTING_OVERLOADS`. (REQ-6271)
- **K14033 DataClassInheritedMemberConflict:**
  `KotlinDataClassInheritedMemberCheck` looks up, for each synthesized
  name the class does not declare itself, the first inherited method of
  that name in the override table (`SPC-1640`), and fires when its arity
  differs from the synthesized member or it is final; an incomplete
  table silences the check. Stage: semantic analysis. Message:
  `"A 'data class' cannot generate '{0}': the member of that name inherited from '{1}' is final, or has an incompatible parameter count, so the compiler-generated member cannot validly override it. Adjust or remove '{1}''s '{0}', or drop 'data'."`
  FIR: `DATA_CLASS_OVERRIDE_CONFLICT`. (REQ-6283)
- **K14034 DataClassCopyOverrideDefaultValues:**
  `KotlinDataClassInheritedMemberCheck` finds an inherited `copy` of
  arity `N` that is overridable (open, abstract, override, or
  interface-declared). Stage: semantic analysis. Message:
  `"A 'data class' cannot generate 'copy': it would override the inherited 'copy' from '{0}', but every parameter of a generated 'copy' has a default value, and an override may not declare default values. Make '{0}''s 'copy' final, or drop 'data'."`
  FIR: `DATA_CLASS_OVERRIDE_DEFAULT_VALUES`. (REQ-6284)

### Functional interface rules (syntax and semantic analysis)

- **K14007 FunInterfaceInvalidMembers:** Checked in two complementary
  passes, both anchored at the interface name:
  - Syntax analysis (`FunInterfaceInvalidMembers` in `vlie-parser`):
    flags any `fun interface` declaring more than one own abstract
    `KT_FUN_DECL` (no `KT_BLOCK` and no `=` body), or zero own abstract
    methods when no supertypes (`KT_SUPER_TYPE_LIST` with any
    `KT_DELEGATION_SPECIFIER`) are listed.
  - Semantic analysis (`KotlinFunInterfaceInheritedMembersCheck` in
    `vlie-analysis`) reads the override table (`SPC-1640`) when syntax
    analysis has counted at most one own abstract method. It counts the
    inherited signatures that are abstract and that the interface does
    not declare, and the abstract functions it does declare. A nearer
    declaration replaces the inherited one, including an abstract
    override of a default. Unrelated inherited functions count once only
    when their signatures and JVM erasures agree, so a Java `Integer`
    and a Kotlin `Int` parameter count twice. The count excludes
    `equals(Any?)`, `hashCode()` and `toString()`. An incomplete table
    or a signature it can't decide stops the check. A count other than
    one produces `K14007`.
  - Message:
    `"A 'fun interface' must have exactly one abstract method. Adjust the members, or drop 'fun'."`
    FIR: `FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS`. (REQ-6257)
- **K14015 FunInterfaceAbstractProperty:** Every abstract
  `KT_PROPERTY_DECL` (no direct-child `EQ`, no `KT_PROPERTY_DELEGATE`,
  and no accessor with a `KT_BLOCK` or `=` body) in a `fun interface`.
  Message:
  `"A 'fun interface' cannot have abstract properties. Give the property a getter, or move it out of the functional interface."`
  FIR: `FUN_INTERFACE_CANNOT_HAVE_ABSTRACT_PROPERTIES`. (REQ-6265)
- **K14016 FunInterfaceAbstractMethodWithTypeParameters:** An abstract
  method of a `fun interface` carrying a `KT_TYPE_PARAM_LIST`. Message:
  `"The abstract method of a 'fun interface' cannot declare type parameters. Remove the type parameters, or drop 'fun'."`
  FIR: `FUN_INTERFACE_ABSTRACT_METHOD_WITH_TYPE_PARAMETERS`. (REQ-6266)
- **K14017 FunInterfaceAbstractMethodWithDefaultValue:** A `KT_PARAM`
  with a direct-child `EQ` on an abstract method of a `fun interface`.
  Message:
  `"The abstract method of a 'fun interface' cannot have parameters with default values. Remove the default value, or drop 'fun'."`
  FIR: `FUN_INTERFACE_ABSTRACT_METHOD_WITH_DEFAULT_VALUE`. (REQ-6267)

### Annotation class rules (syntax analysis)

- **K14009 AnnotationClassMember:** Each `KT_FUN_DECL` or
  `KT_PROPERTY_DECL` directly in an annotation class body, flagged at
  the member name. Message:
  `"An annotation class cannot declare members. Remove '{0}', or convert the class to a regular class."`
  FIR: `ANNOTATION_CLASS_MEMBER`. (REQ-6259)
- **K14012 AnnotationClassSupertype:** An annotation class with a
  `KT_SUPER_TYPE_LIST` holding any `KT_DELEGATION_SPECIFIER`. Message:
  `"An annotation class cannot declare supertypes. Remove the supertype from '{0}', or convert it to a regular class."`
  FIR: `SUPERTYPES_FOR_ANNOTATION_CLASS`. (REQ-6262)
- **K14019 LocalAnnotationClass:** An annotation class with a `KT_BLOCK`
  or `KT_LAMBDA_EXPR` ancestor (`is_in_executable_scope`). Message:
  `"An annotation class cannot be local. Declare '{0}' at the top level or as a member of a class."`
  FIR: `LOCAL_ANNOTATION_CLASS_ERROR`. (REQ-6269)

### Value class rules

All value class rules apply uniformly to both `value class` and
`inline class` declarations (plain `KT_CLASS_DECL` — excluding
interfaces, enum classes, and annotation classes — carrying `value` or
`inline`, and item-tree classes whose `Modifiers::is_value_class`
predicate holds).

- **K14010 ValueClassInvalidParameters:** A `value` or `inline` class
  whose primary constructor is missing or does not hold exactly one
  final (non-`open`), non-`vararg`, read-only (`val`) `KT_CLASS_PARAM`
  (rejecting missing `val`, `var`, `vararg`, and `open`; accepting
  `final val` and `override val`), flagged at the class name. Stage:
  syntax analysis. Message:
  `"A 'value' class must have exactly one read-only ('val') constructor parameter. Adjust the constructor, or use a regular class."`
  FIR: `INLINE_CLASS_CONSTRUCTOR_WRONG_PARAMETERS_SIZE`,
  `VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER`. (REQ-6260)
- **K14020 LocalValueClass:** A `value` or `inline` class with an
  executable-scope ancestor. Stage: syntax analysis. Message:
  `"A 'value' class cannot be local. Declare '{0}' at the top level or as a nested member of a class."`
  FIR: `VALUE_CLASS_NOT_TOP_LEVEL`. (REQ-6270)
- **K14022 ValueClassNotFinal:** `abstract` or `open` on a `value` or
  `inline` class. Stage: syntax analysis. Message:
  `"A 'value' class is always implicitly final and cannot be marked 'abstract' or 'open'. Remove the modifier."`
  (REQ-6272)
- **K14023 InnerValueClass:** `inner` on a `value` or `inline` class.
  Stage: syntax analysis. Message:
  `"A 'value' class cannot be an 'inner' class. Remove the 'inner' modifier, or use a top-level or nested non-inner class."`
  (REQ-6273)
- **K14024 ValueClassBackingField:** Each direct-child
  `KT_PROPERTY_DECL` with a direct-child `EQ` initializer (argument the
  quoted property name) in a `value` or `inline` class body; `init`
  blocks and getter-only properties are valid. Stage: syntax analysis.
  Message:
  `"A 'value' class cannot declare the property {0} with a backing field; it may only have its single primary-constructor property and computed members. Remove the initializer."`
  (REQ-6274)
- **K14037 ValueClassDelegatedProperty:** Each direct-child
  `KT_PROPERTY_DECL` with a `KT_PROPERTY_DELEGATE` child (argument the
  quoted property name) in a `value` or `inline` class body. Stage:
  syntax analysis. Message:
  `"A 'value' class cannot declare the delegated property {0}; it may only have its single primary-constructor property and computed members. Remove the 'by' clause."`
  (REQ-6274)
- **K14025 ValueClassRecursiveContainment:**
  `KotlinValueClassRecursiveContainmentCheck` follows the single
  primary-constructor parameter type through source `value` and `inline`
  classes, resolving each step against its declaring file's import map,
  and fires when the chain revisits the starting class. It bails on any
  unresolved, opaque, non-value, or invalid-parameter step. Stage:
  semantic analysis. Message:
  `"A 'value' class cannot contain itself as its constructor-parameter type, directly or through another 'value' class. Break the cycle."`
  FIR: `VALUE_CLASS_CANNOT_BE_RECURSIVE`. (REQ-6275)
- **K14026 ValueClassIllegalSupertype:** A `value` or `inline` class's
  supertype resolves to an extendable `DeclKind::Class`. Stage: semantic
  analysis. Message:
  `"A 'value' class cannot extend a class '{0}'. Value classes may only implement interfaces."`
  FIR: `VALUE_CLASS_CANNOT_EXTEND_CLASSES`. (REQ-6276)

### Sealed rules

- **K14013 NonPrivateOrProtectedConstructorInSealed:** A `sealed` class
  primary or secondary constructor with explicit `public` or `internal`
  (`protected` is legal). Stage: syntax analysis. Message:
  `"A sealed class constructor may only be 'private' or 'protected'. Remove the modifier, or use 'protected'."`
  FIR: `NON_PRIVATE_OR_PROTECTED_CONSTRUCTOR_IN_SEALED`. (REQ-6263)
- **K14028 SealedInheritorInDifferentPackage:** A source supertype with
  `Modifiers::SEALED` whose declaring file's package differs from the
  subclass file's package (`cx.import_map.package`), including default
  vs. named packages, flagged at the supertype range; classpath sealed
  supertypes are skipped. Stage: semantic analysis. Message:
  `"A sealed class or interface's direct subclass must be declared in the same package as it. Move '{0}' into package '{1}', or move '{2}' into '{1}'."`
  FIR: `SEALED_INHERITOR_IN_DIFFERENT_PACKAGE`. (REQ-6278)
- **K14029 SealedSupertypeInLocalClass:**
  `KotlinSealedSupertypeInLocalClassCheck` on `KT_CLASS_DECL` and
  `KT_OBJECT_DECL` finds an executable-scope ancestor and a supertype
  resolving to a declaration with `Modifiers::SEALED`. Stage: semantic
  analysis. Message:
  `"A local class or object cannot extend a sealed class or interface '{0}'. Move '{1}' out of the local scope."`
  FIR: `SEALED_SUPERTYPE_IN_LOCAL_CLASS`. (REQ-6279)
- **K14036 SealedInheritorInDifferentModule:** Both the subclass file
  and the sealed type's declaring file have known IDs in
  `vlie_salsa::ModuleAssignments` (populated by workspace bootstrap in
  `crates/vlie-workspace/src/bootstrap.rs` from `.vlie/project.json`
  module IDs and convention-detected module roots, or by the gold
  harness from `// MODULE: <id>` headers) and the IDs differ. An
  unassigned file never fires the check (REQ-1112); it can fire
  alongside `K14028` on the same edge. Stage: semantic analysis.
  Message:
  `"A sealed class or interface's direct subclass must be declared in the same module as it. Move '{0}' into module '{1}', or move '{2}' into '{1}'."`
  FIR: `SEALED_INHERITOR_IN_DIFFERENT_MODULE`. (REQ-6286)

### Instantiation rules (inference)

`infer_constructor_call` (`walk::call`) checks the class a Kotlin call
constructs by its `DeclKind` and `Modifiers` (`SEALED` before
`ABSTRACT`). A receiverless call reaches it when value-namespace
resolution finds nothing and the callee re-resolves as a type with
`resolve_name_as_type_id`, a package-qualified call `a.b.C(x)` when `a`
means no value or type at the call and selection reaches the classifier
after considering the package's top-level functions (`SPC-0550`), and a
call `Outer.Nested(x)` through a class name when `Outer` declares a
nested class or object of that name that isn't `inner`. An object takes
the call with its `operator fun invoke`, and a class that is sealed, an
interface, or whose constructors don't take the arguments takes it with
its companion's `invoke`; only a call no `invoke` takes reports:

- **K14031 AbstractClassInstantiated:** The callee is an `abstract`
  `DeclKind::Class`. Message:
  `"An abstract class cannot be instantiated directly. Instantiate one of its concrete subclasses instead."`
  FIR: `CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS`. (REQ-6281)
- **K14032 SealedClassInstantiated:** The callee is a `sealed` class.
  Message:
  `"A sealed class cannot be instantiated directly. Instantiate one of its permitted subclasses instead."`
  FIR: `SEALED_CLASS_CONSTRUCTOR_CALL`. (REQ-6282) Callable references
  to a visible abstract or sealed class constructor report the
  corresponding instantiation diagnostic. `K14031` points at the
  selected name and `K14032` at the reference expression. A hidden
  constructor reports `K04002`.
- **K14035 ObjectOrInterfaceInstantiated:** The callee is a source
  `DeclKind::Object`, `CompanionObject`, or `Interface` whose item-tree
  body declares neither an `operator` member named `invoke` nor a direct
  `MemberItem::Nested` companion object. A `fun interface`
  (`Modifiers::FUN`), any type with a companion, and bytecode callees
  are excluded. Message:
  `"An 'object' or 'interface' cannot be instantiated with a call. Remove the call, or reference the '{0}' directly."`
  FIR: `CONSTRUCTOR_IN_OBJECT`, `CONSTRUCTOR_IN_INTERFACE`,
  `NO_CONSTRUCTOR`. (REQ-6285)

## Failure paths

- **Undecidable semantic facts:** Under `SPC-1500`'s sound-subset
  policy, model-level class-kind checks stay silent whenever an
  unresolved or opaque supertype, unresolved or unsupported callee, or
  unassigned module prevents deciding the rule with certainty.
- Syntax-analysis codes emit and continue: `K14001` keeps the first
  companion; `K14007` analyzes the interface as plain; `K14010` analyzes
  the class as regular; `K14011` treats the constructor as private;
  `K14012` and `K14013` ignore the supertype list or modifier; `K14017`
  ignores the default for arity; `K14020` analyzes as a regular local
  class; `K14022` as final; `K14023` as non-inner; `K14024` and `K14037`
  ignore the member.
- `K14018` and `K14026`: the invalid supertype edge is treated as
  `Any`/`TypeKind::Error`.
- `K14025`, `K14028`, `K14029`, and `K14036`: the supertype edge or
  parameter type stays as declared.
- `K14033` and `K14034`: the class continues analysis as a plain class.
- `K14030`: the comparison types as `Boolean`.
- `K14031`, `K14032`, and `K14035`: the call types as `TypeKind::Error`
  and argument inference continues unaffected.
- **Pending-marker non-code entries:** The umbrella groupings `K14NNN`
  `ObjectConstructorError` (realized by `K14005`, `K14031`, and
  `K14035`) and `K14NNN` `SealedTypeError` (realized by `K14013`,
  `K14028`, `K14029`, `K14032`, and `K14036`) carry no standalone
  descriptor or code (`SPC-1500`).
