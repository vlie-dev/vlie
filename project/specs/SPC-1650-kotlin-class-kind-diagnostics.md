---
id: SPC-1650
artifact: spec
status: live
revised: 2027-01-02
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
  `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
  (`K14001`–`K14037`), all `Error` with `Counterpart::Kotlinc`. All 37
  are actively emitted.
- **Fixtures:** under
  `tests/diagnostics/kotlin/14-class-kind-semantics/`, targeting the
  rows of the condition table below.
- **Emitting crates:**
- `vlie-syntax-check-kotlin` (`class_object.rs`): 25 syntax-analysis
  codes (`K14001`–`K14017`, `K14019`–`K14024`, `K14027`, `K14037`).
- `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`,
  `semantic/inheritance/class_kind.rs`): 9 semantic-analysis checks
  (`K14007` inherited-member facet, `K14018`, `K14025`, `K14026`,
  `K14028`, `K14029`, `K14033`, `K14034`, `K14036`).
- `vlie-inference-type-attribution` (`operand_attribution.rs`):
  `K14030`.
- `vlie-inference-expressions` (`invocation_attribution.rs`): `K14031`,
  `K14032`, `K14035`.
- `vlie-inference-expression-disambiguation`
  (`callable_ref_declarations.rs`, `callable_ref_mod.rs`): `K14031`,
  `K14032`.

## Scope

Theme `14` covers rules that depend on a Kotlin declaration's class
kind: `data`, `value`/inline, `enum`, `annotation`, `object`,
`interface`, `fun interface`, and `sealed`, along with companion and
constructor shape. It holds 37 implemented codes (`K14001`–`K14037`).

## Boundary

- Structural checks run in `vlie-syntax-check-kotlin` over the CST;
  model-level supertype, recursion, and inherited-member checks run in
  `vlie-analysis-inheritance-kotlin` over the resolved item tree; enum
  comparison and instantiation checks (`K14030`, `K14031`, `K14032`,
  `K14035`) emit during the `vlie-inference-bodies` walk.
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
  (`SPC-1640`) on `KT_SUPER_TYPE_LIST`. A final-class supertype is
  `K13016`, and under an enum also `K14018`.
- Hand-offs to other themes:
- Multiple `vararg` parameters on constructors or functions: `K02023`
  (`SPC-1530`).
- `when` exhaustiveness over sealed hierarchies: theme `22`
  (`SPC-1730`).
- Object and enum type-parameter placement (`K14014`, `K14008`) lives in
  this theme rather than theme `09`.

## Behaviour

Every descriptor in theme `14` has severity `Error`.

| Code     | Name                                            | Severity | Counterpart                                                                                                                                           | Stage                                                                                                                                                          |
| -------- | ----------------------------------------------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K14001` | `KMultipleCompanionObjects`                     | Error    | `kotlinc["MANY_COMPANION_OBJECTS"]`                                                                                                                   | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14002` | `KCompanionObjectInInvalidContext`              | Error    | `kotlinc["WRONG_MODIFIER_CONTAINING_DECLARATION", "NESTED_CLASS_NOT_ALLOWED"]`                                                                        | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14003` | `KAbstractOrOpenModifierOnEnum`                 | Error    | `kotlinc["WRONG_MODIFIER_TARGET"]`                                                                                                                    | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14004` | `KDataClassWithoutPrimaryConstructor`           | Error    | `kotlinc["DATA_CLASS_WITHOUT_PARAMETERS"]`                                                                                                            | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14005` | `KConstructorInObjectOrInterface`               | Error    | `kotlinc["CONSTRUCTOR_IN_OBJECT", "CONSTRUCTOR_IN_INTERFACE"]`                                                                                        | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14006` | `KDataClassInvalidParameter`                    | Error    | `kotlinc["DATA_CLASS_NOT_PROPERTY_PARAMETER", "DATA_CLASS_VARARG_PARAMETER"]`                                                                         | `vlie-syntax-check-kotlin` (`class_object/data_class.rs`)                                                                                                      |
| `K14007` | `KFunInterfaceInvalidMembers`                   | Error    | `kotlinc["FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS"]`                                                                                            | `vlie-syntax-check-kotlin` (`class_object.rs`), `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/class_kind.rs`)                                      |
| `K14008` | `KTypeParametersInEnum`                         | Error    | `kotlinc["TYPE_PARAMETERS_IN_ENUM"]`                                                                                                                  | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14009` | `KAnnotationClassMember`                        | Error    | `kotlinc["ANNOTATION_CLASS_MEMBER"]`                                                                                                                  | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14010` | `KValueClassInvalidParameters`                  | Error    | `kotlinc["INLINE_CLASS_CONSTRUCTOR_WRONG_PARAMETERS_SIZE", "VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER", "VALUE_CLASS_EMPTY_CONSTRUCTOR"]` | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14011` | `KNonPrivateConstructorInEnum`                  | Error    | `kotlinc["NON_PRIVATE_CONSTRUCTOR_IN_ENUM"]`                                                                                                          | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14012` | `KAnnotationClassSupertype`                     | Error    | `kotlinc["SUPERTYPES_FOR_ANNOTATION_CLASS"]`                                                                                                          | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14013` | `KNonPrivateOrProtectedConstructorInSealed`     | Error    | `kotlinc["NON_PRIVATE_OR_PROTECTED_CONSTRUCTOR_IN_SEALED"]`                                                                                           | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14014` | `KTypeParametersInObject`                       | Error    | `kotlinc["TYPE_PARAMETERS_IN_OBJECT"]`                                                                                                                | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14015` | `KFunInterfaceAbstractProperty`                 | Error    | `kotlinc["FUN_INTERFACE_CANNOT_HAVE_ABSTRACT_PROPERTIES"]`                                                                                            | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14016` | `KFunInterfaceAbstractMethodWithTypeParameters` | Error    | `kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_TYPE_PARAMETERS"]`                                                                                       | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14017` | `KFunInterfaceAbstractMethodWithDefaultValue`   | Error    | `kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_DEFAULT_VALUE"]`                                                                                         | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14018` | `KClassInSupertypeForEnum`                      | Error    | `kotlinc["CLASS_IN_SUPERTYPE_FOR_ENUM"]`                                                                                                              | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                                                                                                 |
| `K14019` | `KLocalAnnotationClass`                         | Error    | `kotlinc["LOCAL_ANNOTATION_CLASS_ERROR"]`                                                                                                             | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14020` | `KLocalValueClass`                              | Error    | `kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"]`                                                                                                                | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14021` | `KDataClassOwnMemberConflict`                   | Error    | `kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"]`                                                                                                             | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14022` | `KValueClassNotFinal`                           | Error    | `kotlinc["VALUE_CLASS_NOT_FINAL"]`                                                                                                                    | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14023` | `KInnerValueClass`                              | Error    | `kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"]`                                                                                                                | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14024` | `KValueClassBackingField`                       | Error    | `kotlinc["PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS"]`                                                                                           | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14037` | `KValueClassDelegatedProperty`                  | Error    | `kotlinc["DELEGATED_PROPERTY_INSIDE_VALUE_CLASS"]`                                                                                                    | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14025` | `KValueClassRecursiveContainment`               | Error    | `kotlinc["VALUE_CLASS_CANNOT_BE_RECURSIVE"]`                                                                                                          | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/class_kind.rs`)                                                                                      |
| `K14026` | `KValueClassIllegalSupertype`                   | Error    | `kotlinc["VALUE_CLASS_CANNOT_EXTEND_CLASSES"]`                                                                                                        | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                                                                                                 |
| `K14027` | `KEnumEntryConstructorArityMismatch`            | Error    | `kotlinc["NO_VALUE_FOR_PARAMETER", "TOO_MANY_ARGUMENTS"]`                                                                                             | `vlie-syntax-check-kotlin` (`class_object.rs`)                                                                                                                 |
| `K14028` | `KSealedInheritorInDifferentPackage`            | Error    | `kotlinc["SEALED_INHERITOR_IN_DIFFERENT_PACKAGE"]`                                                                                                    | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                                                                                                 |
| `K14029` | `KSealedSupertypeInLocalClass`                  | Error    | `kotlinc["SEALED_SUPERTYPE_IN_LOCAL_CLASS"]`                                                                                                          | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/class_kind.rs`)                                                                                      |
| `K14030` | `KIncompatibleEnumComparison`                   | Error    | `kotlinc["INCOMPATIBLE_ENUM_COMPARISON_ERROR", "EQUALITY_NOT_APPLICABLE"]`                                                                            | `vlie-inference-type-attribution` (`operand_attribution.rs`)                                                                                                   |
| `K14031` | `KAbstractClassInstantiated`                    | Error    | `kotlinc["CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS"]`                                                                                                   | `vlie-inference-expressions` (`invocation_attribution.rs`), `vlie-inference-expression-disambiguation` (`callable_ref_declarations.rs`, `callable_ref_mod.rs`) |
| `K14032` | `KSealedClassInstantiated`                      | Error    | `kotlinc["SEALED_CLASS_CONSTRUCTOR_CALL"]`                                                                                                            | `vlie-inference-expressions` (`invocation_attribution.rs`), `vlie-inference-expression-disambiguation` (`callable_ref_declarations.rs`, `callable_ref_mod.rs`) |
| `K14033` | `KDataClassInheritedMemberConflict`             | Error    | `kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"]`                                                                                                             | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/class_kind.rs`)                                                                                      |
| `K14034` | `KDataClassCopyOverrideDefaultValues`           | Error    | `kotlinc["DATA_CLASS_OVERRIDE_DEFAULT_VALUES"]`                                                                                                       | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance/class_kind.rs`)                                                                                      |
| `K14035` | `KObjectOrInterfaceInstantiated`                | Error    | `kotlinc["INTERFACE_AS_FUNCTION", "FUNCTION_EXPECTED"]`                                                                                               | `vlie-inference-expressions` (`invocation_attribution.rs`)                                                                                                     |
| `K14036` | `KSealedInheritorInDifferentModule`             | Error    | `kotlinc["SEALED_INHERITOR_IN_DIFFERENT_MODULE"]`                                                                                                     | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`)                                                                                                 |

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
  a `KT_OBJECT_DECL` (including a companion), a `KT_OBJECT_LITERAL` or
  an interface `KT_CLASS_DECL`. Message:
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
- **K14018 ClassInSupertypeForEnum:** An enum's supertype resolves to a
  class, final or not; a final one is reported as `K13016` too.
  Unresolved or opaque supertypes suppress the check. Stage: semantic
  analysis. Message:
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
  Constructor arity ranges are sorted once, with prefix maximum upper
  bounds for binary searching each enum entry’s argument count.
- **K14030 IncompatibleEnumComparison:**
  `check_incompatible_enum_comparison` in the Kotlin arm of
  `binary_op_combine` (`vlie-inference-operand-attribution`,
  `numeric_and_condition_attribution.rs`) for `==`/`!=` finds both
  operands `Applied` with `DeclKind::Enum` and neither a subtype of the
  other per `SubtypeChecker`; a shared interface does not suppress it,
  two nullable operands do, and `===`/`!==` are checked the same way.
  Stage: inference. Message:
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
  unrelated final or sealed classes and mismatched primitives—are
  outside `K14030`.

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
  `fun component1(extra: Int)`) and generic functions are accepted. A
  recovered function without a name cannot match a generated member.
  Stage: syntax analysis. Message:
  `"A 'data class' cannot declare '{0}' with the same signature as the compiler-generated member. Remove or rename '{0}', or drop 'data'."`
  FIR: `CONFLICTING_OVERLOADS`. (REQ-6271)
- **K14033 DataClassInheritedMemberConflict:**
  `KotlinDataClassInheritedMemberCheck` reads each generated method's
  direct overrides from the override table (`SPC-1640`). It fires when
  the first matching inherited method is final. A written method that
  overrides that same declaration takes precedence. An overload with
  another signature leaves the generated method subject to both
  inherited-member checks. An incomplete table silences both checks. A
  package-private Java method in another package cannot conflict with a
  generated member. Stage: semantic analysis. Message:
  `"A 'data class' cannot generate '{0}': the member of that name inherited from '{1}' is final, so the compiler-generated member cannot override it. Adjust or remove '{1}''s '{0}', or drop 'data'."`
  FIR: `DATA_CLASS_OVERRIDE_CONFLICT`. (REQ-6283)
- **K14034 DataClassCopyOverrideDefaultValues:**
  `KotlinDataClassInheritedMemberCheck` finds an inherited `copy` of the
  synthesized signature that is overridable (open, abstract, override,
  or interface-declared). Stage: semantic analysis. Message:
  `"A 'data class' cannot generate 'copy': it would override the inherited 'copy' from '{0}', but every parameter of a generated 'copy' has a default value, and an override may not declare default values. Make '{0}''s 'copy' final, or drop 'data'."`
  FIR: `DATA_CLASS_OVERRIDE_DEFAULT_VALUES`. (REQ-6284)

### Functional interface rules (syntax and semantic analysis)

- **K14007 FunInterfaceInvalidMembers:** Checked in two complementary
  passes, both anchored at the interface name:
  - Syntax analysis (`FunInterfaceInvalidMembers` in
    `vlie-syntax-check-kotlin`): flags any `fun interface` declaring
    more than one own abstract `KT_FUN_DECL` (no `KT_BLOCK` and no `=`
    body), or zero own abstract methods when no supertypes
    (`KT_SUPER_TYPE_LIST` with any `KT_DELEGATION_SPECIFIER`) are
    listed.
  - Semantic analysis (`KotlinFunInterfaceInheritedMembersCheck` in
    `vlie-analysis-inheritance-kotlin`) reads the override table
    (`SPC-1640`) when syntax analysis has counted at most one own
    abstract method. It counts the inherited signatures that are
    abstract and that the interface does not declare, and the abstract
    functions it does declare. A nearer declaration replaces the
    inherited one, including an abstract override of a default.
    Unrelated inherited functions count once only when their signatures
    and JVM erasures agree, so a Java `Integer` and a Kotlin `Int`
    parameter count twice. An abstract `equals(Any?)`, `hashCode()` or
    `toString()` counts when Kotlin source declares it, and doesn't when
    a Java interface restates it. An incomplete table or a signature it
    can't decide stops the check. A count other than one produces
    `K14007`.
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
  and fires when the chain revisits any class it has passed. It bails on
  any unresolved, opaque, non-value, or invalid-parameter step. Stage:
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
  vs. named packages, flagged at the supertype range. A sealed Kotlin
  supertype from a class file is compared by its own package; a sealed
  Java one is skipped. Stage: semantic analysis. Message:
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
  `crates/workspace/vlie-workspace/src/bootstrap/inputs.rs` from
  `.vlie/project.json` module IDs and convention-detected module roots,
  or by the gold harness from `// MODULE: <id>` headers) and the IDs
  differ. An unassigned file never fires the check for a source
  supertype (REQ-1112). A sealed Kotlin supertype from a class file is
  in a library's module, so the check always fires, naming it
  `<library>`; it can fire alongside `K14028` on the same edge. Stage:
  semantic analysis. Message:
  `"A sealed class or interface's direct subclass must be declared in the same module as it. Move '{0}' into module '{1}', or move '{2}' into '{1}'."`
  FIR: `SEALED_INHERITOR_IN_DIFFERENT_MODULE`. (REQ-6286)

### Instantiation rules (inference)

`infer_constructor_call` (`vlie-inference-expressions`,
`invocation_attribution.rs`) checks the class a Kotlin call constructs
by its `DeclKind` and `Modifiers` (`SEALED` before `ABSTRACT`). A
receiverless call reaches it when value-namespace resolution finds
nothing and the callee re-resolves as a type with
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
  body declares neither an `operator` member named `invoke` nor a
  companion object with one or with a supertype, or a Java interface
  from a class file. A functional Java interface and a `fun interface`
  called with a function are excluded, as is a Kotlin object or
  interface from a class file. Java SAM eligibility reads the same
  constructor parameter descriptor as call attribution, so an interface
  with inherited equivalent abstract methods remains functional before
  omitted type arguments are inferred. Message:
  `"An 'object' or 'interface' cannot be instantiated with a call. Remove the call, or reference the '{0}' directly."`
  FIR: `CONSTRUCTOR_IN_OBJECT`, `CONSTRUCTOR_IN_INTERFACE`,
  `NO_CONSTRUCTOR`. (REQ-6285)

### Conditions

| Code     | Condition                                  | Kind      | What the fixture shows                                                                             |
| -------- | ------------------------------------------ | --------- | -------------------------------------------------------------------------------------------------- |
| `K14001` | `second-companion`                         | fires     | a class with two companion objects                                                                 |
| `K14001` | `one-per-class`                            | near-miss | an outer and a nested class with one each                                                          |
| `K14001` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14001` | -                                          | gate      | no language version changes the result                                                             |
| `K14001` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14001` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14002` | `top-level`                                | fires     | a companion object at file level                                                                   |
| `K14002` | `object-body`                              | fires     | a companion object in an object                                                                    |
| `K14002` | `enum-entry-body`                          | fires     | a companion object in an enum entry body                                                           |
| `K14002` | `class-like-owners`                        | near-miss | companion objects in a class, interface, enum and annotation class                                 |
| `K14002` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14002` | -                                          | gate      | no language version changes the result                                                             |
| `K14002` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14002` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14003` | `abstract`                                 | fires     | an `abstract enum class`                                                                           |
| `K14003` | `open`                                     | fires     | an `open enum class`                                                                               |
| `K14003` | `abstract-member`                          | near-miss | an enum with an abstract member                                                                    |
| `K14003` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14003` | -                                          | gate      | no language version changes the result                                                             |
| `K14003` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14003` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14004` | `no-constructor`                           | fires     | a `data class` with no constructor                                                                 |
| `K14004` | `empty-parameter-list`                     | fires     | a `data class` with `()`                                                                           |
| `K14004` | `secondary-only`                           | fires     | a `data class` with only a secondary constructor                                                   |
| `K14004` | `with-parameters`                          | near-miss | a `data class` with properties and a body                                                          |
| `K14004` | `data-object`                              | near-miss | a `data object`, which needs no constructor                                                        |
| `K14004` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14004` | -                                          | gate      | no language version changes the result                                                             |
| `K14004` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14004` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14005` | `object-primary`                           | fires     | a primary constructor on an object                                                                 |
| `K14005` | `object-secondary`                         | fires     | a secondary constructor in an object                                                               |
| `K14005` | `companion-primary`                        | fires     | a primary constructor on a companion object                                                        |
| `K14005` | `anonymous-object`                         | fires     | a constructor in an object expression                                                              |
| `K14005` | `interface-primary`                        | fires     | a parameter list on an interface                                                                   |
| `K14005` | `interface-primary-keyword`                | fires     | the `constructor` keyword on an interface header                                                   |
| `K14005` | `interface-secondary`                      | fires     | a secondary constructor in an interface                                                            |
| `K14005` | `class-primary`                            | near-miss | a class with a primary constructor                                                                 |
| `K14005` | `class-secondary`                          | near-miss | a class with a secondary constructor                                                               |
| `K14005` | `object-without`                           | near-miss | an object without a constructor                                                                    |
| `K14005` | `interface-without`                        | near-miss | an interface without a constructor                                                                 |
| `K14005` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14005` | -                                          | gate      | no language version changes the result                                                             |
| `K14005` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14005` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14006` | `non-property`                             | fires     | parameters without `val` or `var`                                                                  |
| `K14006` | `vararg`                                   | fires     | a `vararg val` parameter                                                                           |
| `K14006` | `stray-comma-in-data-class`                | fires     | a comma where a parameter is expected                                                              |
| `K14006` | `val-and-var`                              | near-miss | `val` and `var` parameters                                                                         |
| `K14006` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14006` | -                                          | gate      | no language version changes the result                                                             |
| `K14006` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14006` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14007` | `two-declared`                             | fires     | two abstract functions                                                                             |
| `K14007` | `zero-declared`                            | fires     | only a function with a body and no supertype                                                       |
| `K14007` | `inherited-none`                           | fires     | a supertype with no abstract function                                                              |
| `K14007` | `inherited-two`                            | fires     | one abstract function from each of two supertypes                                                  |
| `K14007` | `inherited-abstract-overload`              | fires     | an abstract overload of an inherited function                                                      |
| `K14007` | `concrete-override`                        | fires     | the only inherited function is implemented                                                         |
| `K14007` | `distinct-inherited-primitive-and-wrapper` | fires     | a Java `Integer` and a Kotlin `Int` signature                                                      |
| `K14007` | `declared-any-member`                      | fires     | an abstract `toString()` beside an inherited function                                              |
| `K14007` | `inherited-any-member`                     | fires     | an abstract `hashCode()` from a Kotlin supertype                                                   |
| `K14007` | `single-declared`                          | near-miss | one abstract function                                                                              |
| `K14007` | `inherited-single`                         | near-miss | one function from a supertype or a function type                                                   |
| `K14007` | `concrete-overload`                        | near-miss | an overload with a body                                                                            |
| `K14007` | `reabstracts-default`                      | near-miss | an inherited default declared abstract again                                                       |
| `K14007` | `implementing-class`                       | near-miss | a class that implements the interface                                                              |
| `K14007` | `sam-constructor`                          | near-miss | a SAM constructor call                                                                             |
| `K14007` | `uncertain-signature`                      | unknown   | parameter types that don't resolve                                                                 |
| `K14007` | -                                          | gate      | no language version changes the count                                                              |
| `K14007` | `jar-two`                                  | binary    | two interfaces from the JDK                                                                        |
| `K14007` | `jar-single`                               | binary    | one interface from the JDK                                                                         |
| `K14007` | `jar-any-member`                           | binary    | `Comparator`, which restates `equals`                                                              |
| `K14007` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14008` | `enum`                                     | fires     | an enum with a type parameter                                                                      |
| `K14008` | `enum-without`                             | near-miss | an enum without type parameters                                                                    |
| `K14008` | `generic-class`                            | near-miss | a generic class                                                                                    |
| `K14008` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14008` | -                                          | gate      | no language version changes the result                                                             |
| `K14008` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14008` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14009` | `function`                                 | fires     | a function in an annotation class                                                                  |
| `K14009` | `property`                                 | fires     | a property in an annotation class                                                                  |
| `K14009` | `constructor-property`                     | near-miss | a `val` constructor parameter                                                                      |
| `K14009` | `empty-body`                               | near-miss | an empty body                                                                                      |
| `K14009` | `nested-declarations`                      | near-miss | nested classifiers and a companion object                                                          |
| `K14009` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14009` | -                                          | gate      | no language version changes the result                                                             |
| `K14009` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14009` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14010` | `no-constructor`                           | fires     | a value class with no constructor                                                                  |
| `K14010` | `empty-parameter-list`                     | fires     | an empty parameter list                                                                            |
| `K14010` | `two-parameters`                           | fires     | two parameters                                                                                     |
| `K14010` | `var-parameter`                            | fires     | a `var` parameter                                                                                  |
| `K14010` | `plain-parameter`                          | fires     | a parameter without `val`                                                                          |
| `K14010` | `vararg-parameter`                         | fires     | a `vararg val` parameter                                                                           |
| `K14010` | `single-val`                               | near-miss | one `val` parameter                                                                                |
| `K14010` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14010` | -                                          | gate      | multi-field value classes need a compiler flag, not a language version                             |
| `K14010` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14010` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14011` | `public-primary`                           | fires     | a `public` primary constructor                                                                     |
| `K14011` | `internal-primary`                         | fires     | an `internal` primary constructor                                                                  |
| `K14011` | `protected-primary`                        | fires     | a `protected` primary constructor                                                                  |
| `K14011` | `public-secondary`                         | fires     | a `public` secondary constructor                                                                   |
| `K14011` | `private-constructor`                      | near-miss | a `private` constructor                                                                            |
| `K14011` | `implicit-modifier`                        | near-miss | a constructor without a modifier                                                                   |
| `K14011` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14011` | -                                          | gate      | no language version changes the result                                                             |
| `K14011` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14011` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14012` | `class`                                    | fires     | a class supertype                                                                                  |
| `K14012` | `interface`                                | fires     | an interface supertype                                                                             |
| `K14012` | `no-supertype`                             | near-miss | an annotation class without supertypes                                                             |
| `K14012` | `regular-class`                            | near-miss | a regular class with a supertype                                                                   |
| `K14012` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14012` | -                                          | gate      | no language version changes the result                                                             |
| `K14012` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14012` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14013` | `public-primary`                           | fires     | a `public` primary constructor                                                                     |
| `K14013` | `internal-primary`                         | fires     | an `internal` primary constructor                                                                  |
| `K14013` | `public-secondary`                         | fires     | a `public` secondary constructor                                                                   |
| `K14013` | `internal-secondary`                       | fires     | an `internal` secondary constructor                                                                |
| `K14013` | `private-constructor`                      | near-miss | a `private` constructor                                                                            |
| `K14013` | `protected-constructor`                    | near-miss | a `protected` constructor                                                                          |
| `K14013` | `implicit-modifier`                        | near-miss | a constructor without a modifier                                                                   |
| `K14013` | `regular-class`                            | near-miss | a `public` constructor on a class that isn't sealed                                                |
| `K14013` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14013` | -                                          | gate      | no language version changes the result                                                             |
| `K14013` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14013` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14014` | `object`                                   | fires     | a generic object                                                                                   |
| `K14014` | `companion`                                | fires     | a generic companion object                                                                         |
| `K14014` | `object-expression`                        | near-miss | an object expression                                                                               |
| `K14014` | `supertype-type-arguments`                 | near-miss | type arguments on a supertype                                                                      |
| `K14014` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14014` | -                                          | gate      | no language version changes the result                                                             |
| `K14014` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14014` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14015` | `val`                                      | fires     | an abstract `val`                                                                                  |
| `K14015` | `explicit-abstract-var`                    | fires     | a `var` marked `abstract`                                                                          |
| `K14015` | `getter`                                   | near-miss | a property with a getter                                                                           |
| `K14015` | `plain-interface`                          | near-miss | an interface without `fun`                                                                         |
| `K14015` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14015` | -                                          | gate      | no language version changes the result                                                             |
| `K14015` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14015` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14016` | `unbounded`                                | fires     | a type parameter without a bound                                                                   |
| `K14016` | `bounded`                                  | fires     | a type parameter with a bound                                                                      |
| `K14016` | `concrete-generic-method`                  | near-miss | a generic function with a body                                                                     |
| `K14016` | `interface-type-parameter`                 | near-miss | a type parameter on the interface                                                                  |
| `K14016` | `plain-interface`                          | near-miss | an interface without `fun`                                                                         |
| `K14016` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14016` | -                                          | gate      | no language version changes the result                                                             |
| `K14016` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14016` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14017` | `abstract-method`                          | fires     | a default value on the abstract function                                                           |
| `K14017` | `no-default`                               | near-miss | a parameter without a default                                                                      |
| `K14017` | `concrete-method`                          | near-miss | a default on a function with a body                                                                |
| `K14017` | `plain-interface`                          | near-miss | an interface without `fun`                                                                         |
| `K14017` | -                                          | unknown   | the rule reads syntax only and resolves nothing                                                    |
| `K14017` | -                                          | gate      | no language version changes the result                                                             |
| `K14017` | -                                          | binary    | the rule reads no other declaration                                                                |
| `K14017` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14018` | `open-class`                               | fires     | an `open` class supertype                                                                          |
| `K14018` | `abstract-class`                           | fires     | an `abstract` class supertype                                                                      |
| `K14018` | `sealed-class`                             | fires     | a `sealed` class supertype                                                                         |
| `K14018` | `final-class`                              | fires     | a final class supertype, also `K13016`                                                             |
| `K14018` | `interface`                                | near-miss | an interface supertype                                                                             |
| `K14018` | `unresolved-supertype`                     | unknown   | a supertype that doesn't resolve                                                                   |
| `K14018` | -                                          | gate      | no language version lets an enum extend a class                                                    |
| `K14018` | `jar-class`                                | binary    | a class from the JDK                                                                               |
| `K14018` | `jar-interface`                            | binary    | an interface from the JDK                                                                          |
| `K14018` | `later-error`                              | recovery  | an error after the report is still reported                                                        |
| `K14019` | `in-function`                              | fires     | An annotation class in a function body.                                                            |
| `K14019` | `in-init-block`                            | fires     | An annotation class in an `init` block.                                                            |
| `K14019` | `in-local-class`                           | fires     | An annotation class nested in a local class.                                                       |
| `K14019` | `in-lambda`                                | fires     | An annotation class in a lambda body.                                                              |
| `K14019` | `member-of-class`                          | near-miss | An annotation class that is a member of a class.                                                   |
| `K14019` | -                                          | unknown   | The rule reads only where the declaration stands and resolves nothing.                             |
| `K14019` | -                                          | gate      | No language version permits a local annotation class.                                              |
| `K14019` | -                                          | binary    | The rule reads the declaration it reports, which is always source.                                 |
| `K14019` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14020` | `in-function`                              | fires     | A value class in a function body.                                                                  |
| `K14020` | `in-init-block`                            | fires     | A value class in an `init` block.                                                                  |
| `K14020` | `in-local-class`                           | fires     | A value class nested in a local class.                                                             |
| `K14020` | `in-lambda`                                | fires     | A value class in a lambda body.                                                                    |
| `K14020` | `top-level`                                | near-miss | A top-level value class.                                                                           |
| `K14020` | `member-of-class`                          | near-miss | A value class that is a member of a class.                                                         |
| `K14020` | -                                          | unknown   | The rule reads only where the declaration stands and resolves nothing.                             |
| `K14020` | -                                          | gate      | No language version permits a local value class.                                                   |
| `K14020` | -                                          | binary    | The rule reads the declaration it reports, which is always source.                                 |
| `K14020` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14021` | `component`                                | fires     | A declared `component1()`.                                                                         |
| `K14021` | `copy`                                     | fires     | A declared `copy` with the constructor parameter types.                                            |
| `K14021` | `other-parameters`                         | near-miss | `copy` and `component1` with other parameter counts.                                               |
| `K14021` | `leading-zero`                             | near-miss | `component01` and `component0`.                                                                    |
| `K14021` | `index-out-of-range`                       | near-miss | `component99` and `copy2`.                                                                         |
| `K14021` | `vararg-copy`                              | near-miss | A `copy` with a `vararg` parameter.                                                                |
| `K14021` | `generic-member`                           | near-miss | Generic `copy` and `component1` functions.                                                         |
| `K14021` | `extension-member`                         | near-miss | Member extensions named `component1` and `copy`.                                                   |
| `K14021` | -                                          | unknown   | The rule compares the parameter types as written and resolves no name.                             |
| `K14021` | -                                          | gate      | The generated members have the same signatures at every language version.                          |
| `K14021` | -                                          | binary    | The rule reads only the members the data class itself declares.                                    |
| `K14021` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14022` | `abstract`                                 | fires     | An `abstract` value class.                                                                         |
| `K14022` | `open`                                     | fires     | An `open` value class.                                                                             |
| `K14022` | `explicit-final`                           | near-miss | A value class written `final`.                                                                     |
| `K14022` | -                                          | unknown   | The rule reads only the modifiers and resolves nothing.                                            |
| `K14022` | -                                          | gate      | No language version permits a value class that is not final.                                       |
| `K14022` | -                                          | binary    | The rule reads the declaration it reports, which is always source.                                 |
| `K14022` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14023` | `inner`                                    | fires     | An `inner` value class.                                                                            |
| `K14023` | `nested`                                   | near-miss | A nested value class without `inner`.                                                              |
| `K14023` | -                                          | unknown   | The rule reads only the modifiers and resolves nothing.                                            |
| `K14023` | -                                          | gate      | No language version permits an inner value class.                                                  |
| `K14023` | -                                          | binary    | The rule reads the declaration it reports, which is always source.                                 |
| `K14023` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14024` | `initializer`                              | fires     | A body property with an initializer.                                                               |
| `K14024` | `getter-only`                              | near-miss | A computed property with only a getter.                                                            |
| `K14024` | `init-block`                               | near-miss | An `init` block that declares no property.                                                         |
| `K14024` | `member-function`                          | near-miss | A member function.                                                                                 |
| `K14024` | `companion-property`                       | near-miss | A companion object property with an initializer.                                                   |
| `K14024` | -                                          | unknown   | The rule reads only the property syntax and resolves nothing.                                      |
| `K14024` | -                                          | gate      | No language version permits a backing field in a value class body.                                 |
| `K14024` | -                                          | binary    | The rule reads only the members the value class itself declares.                                   |
| `K14024` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14025` | `self-cycle`                               | fires     | A value class holds its own type.                                                                  |
| `K14025` | `two-class-cycle`                          | fires     | Two value classes hold each other.                                                                 |
| `K14025` | `nullable-self`                            | fires     | The parameter type is the class itself, nullable.                                                  |
| `K14025` | `chain-into-cycle`                         | fires     | A value class holds a type from a cycle it is not part of.                                         |
| `K14025` | `through-plain-class`                      | near-miss | A plain class in the chain ends it.                                                                |
| `K14025` | `primitive-parameter`                      | near-miss | The parameter type is `Int`.                                                                       |
| `K14025` | `array-of-self`                            | near-miss | The parameter is an array of the class.                                                            |
| `K14025` | `unresolved-parameter`                     | unknown   | The parameter type does not resolve.                                                               |
| `K14025` | -                                          | gate      | No language version permits a recursive value class.                                               |
| `K14025` | `classpath-value-class`                    | binary    | The chain reaches `kotlin.time.Duration`, a value class from a JAR, and ends.                      |
| `K14025` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14026` | `open-class`                               | fires     | The supertype is an `open` class.                                                                  |
| `K14026` | `abstract-class`                           | fires     | The supertype is an `abstract` class.                                                              |
| `K14026` | `sealed-class`                             | fires     | The supertype is a `sealed` class.                                                                 |
| `K14026` | `interface`                                | near-miss | The supertype is an interface.                                                                     |
| `K14026` | `unresolved-supertype`                     | unknown   | The supertype does not resolve.                                                                    |
| `K14026` | -                                          | gate      | No language version lets a value class extend a class.                                             |
| `K14026` | `classpath-class`                          | binary    | The supertype is `java.lang.Thread`.                                                               |
| `K14026` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14027` | `too-few-arguments`                        | fires     | An entry passes fewer arguments than the constructor requires.                                     |
| `K14027` | `too-many-arguments`                       | fires     | An entry passes more arguments than the constructor takes.                                         |
| `K14027` | `secondary-constructors-only`              | fires     | Entries miss every secondary constructor, a bare entry among them.                                 |
| `K14027` | `implicit-constructor`                     | fires     | An argument to an enum that declares no constructor.                                               |
| `K14027` | `bare-entry`                               | fires     | A bare entry of an enum whose constructor requires an argument.                                    |
| `K14027` | `default-values`                           | near-miss | Entries leave a defaulted parameter out.                                                           |
| `K14027` | `vararg-constructor`                       | near-miss | A `vararg` constructor takes any count.                                                            |
| `K14027` | `secondary-constructor`                    | near-miss | An entry matches the secondary constructor.                                                        |
| `K14027` | `bare-secondary-constructor`               | near-miss | A bare entry matches a secondary constructor without parameters.                                   |
| `K14027` | `lambda-argument`                          | near-miss | Entries pass a lambda, which is not counted.                                                       |
| `K14027` | -                                          | unknown   | The rule counts written arguments and parameters and resolves nothing.                             |
| `K14027` | -                                          | gate      | Entry arguments are checked the same way at every language version.                                |
| `K14027` | -                                          | binary    | The constructors are those of the enum that holds the entry, always source.                        |
| `K14027` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14028` | `other-package`                            | fires     | The subclass is in another named package.                                                          |
| `K14028` | `default-package`                          | fires     | The subclass is in the default package and the sealed class in a named one.                        |
| `K14028` | `same-package`                             | near-miss | A subclass in the package of the sealed class.                                                     |
| `K14028` | `interface-same-package`                   | near-miss | An implementation in the package of the sealed interface.                                          |
| `K14028` | `unresolved-supertype`                     | unknown   | The supertype does not resolve.                                                                    |
| `K14028` | -                                          | gate      | No language version permits a direct subclass in another package.                                  |
| `K14028` | `classpath-sealed-class`                   | binary    | The sealed class is `kotlin.DeepRecursiveScope` from a JAR.                                        |
| `K14028` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14029` | `local-class`                              | fires     | A local class extends a sealed class.                                                              |
| `K14029` | `local-object`                             | fires     | A local object implements a sealed interface.                                                      |
| `K14029` | `in-lambda`                                | fires     | A class in a lambda body implements a sealed interface.                                            |
| `K14029` | `top-level-class`                          | near-miss | A top-level class extends the sealed class.                                                        |
| `K14029` | `unsealed-supertype`                       | near-miss | A local class implements an interface that is not sealed.                                          |
| `K14029` | `unresolved-supertype`                     | unknown   | The supertype does not resolve.                                                                    |
| `K14029` | -                                          | gate      | No language version lets a local class extend a sealed type.                                       |
| `K14029` | `classpath-sealed-interface`               | binary    | The sealed interface is `java.lang.constant.ConstantDesc` from the JDK.                            |
| `K14029` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14030` | `enum-entries`                             | fires     | `==` between entries of two enums.                                                                 |
| `K14030` | `not-equals`                               | fires     | `!=` between parameters of two enum types.                                                         |
| `K14030` | `common-interface`                         | fires     | The two enums implement one interface.                                                             |
| `K14030` | `script-enum-comparison`                   | fires     | The comparison is in a script.                                                                     |
| `K14030` | `identity`                                 | fires     | `===` between two enum types.                                                                      |
| `K14030` | `one-nullable`                             | fires     | One operand is nullable.                                                                           |
| `K14030` | `same-enum`                                | near-miss | Both operands have one enum type.                                                                  |
| `K14030` | `same-enum-with-interface`                 | near-miss | Both operands have one enum type, which implements an interface.                                   |
| `K14030` | `null-operand`                             | near-miss | An enum compared with `null`.                                                                      |
| `K14030` | `not-enums`                                | near-miss | Two unrelated plain classes.                                                                       |
| `K14030` | `both-nullable`                            | near-miss | Both operands are nullable, so both can be `null`.                                                 |
| `K14030` | `unresolved-operand`                       | unknown   | One operand type does not resolve.                                                                 |
| `K14030` | -                                          | gate      | Comparing unrelated enums is an error at every language version.                                   |
| `K14030` | `classpath-enums`                          | binary    | Two enums from the JDK.                                                                            |
| `K14030` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14031` | `bare-call`                                | fires     | A call with no arguments.                                                                          |
| `K14031` | `call-with-arguments`                      | fires     | A call whose arguments fit the constructor.                                                        |
| `K14031` | `qualified-call`                           | fires     | A package-qualified call.                                                                          |
| `K14031` | `nested-class`                             | fires     | A call through the outer class name.                                                               |
| `K14031` | `concrete-class`                           | near-miss | A concrete class is constructed.                                                                   |
| `K14031` | `concrete-subclass`                        | near-miss | A concrete subclass is constructed.                                                                |
| `K14031` | `companion-member`                         | near-miss | A companion member is read through the class name.                                                 |
| `K14031` | `companion-invoke`                         | near-miss | The companion `invoke` takes the call.                                                             |
| `K14031` | `unresolved-callee`                        | unknown   | The called name does not resolve.                                                                  |
| `K14031` | -                                          | gate      | No language version permits creating an abstract class.                                            |
| `K14031` | `classpath-class`                          | binary    | The abstract class is `java.util.TimeZone`.                                                        |
| `K14031` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14032` | `bare-call`                                | fires     | A call with no arguments.                                                                          |
| `K14032` | `call-with-arguments`                      | fires     | A call whose arguments fit the constructor.                                                        |
| `K14032` | `nested-class`                             | fires     | A call through the outer class name.                                                               |
| `K14032` | `concrete-subclass`                        | near-miss | A subclass of the sealed class is constructed.                                                     |
| `K14032` | `companion-invoke`                         | near-miss | The companion `invoke` takes the call.                                                             |
| `K14032` | `unresolved-callee`                        | unknown   | The called name does not resolve.                                                                  |
| `K14032` | -                                          | gate      | No language version permits creating a sealed class.                                               |
| `K14032` | `classpath-class`                          | binary    | The sealed class is `kotlin.DeepRecursiveScope` from a JAR.                                        |
| `K14032` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14033` | `final-copy`                               | fires     | A final inherited `copy` of the generated signature.                                               |
| `K14033` | `own-overload`                             | fires     | A written overload leaves the generated component in conflict.                                     |
| `K14033` | `final-component`                          | fires     | A final inherited `component1()`.                                                                  |
| `K14033` | `open-component`                           | near-miss | An open `component1()` that the generated one overrides.                                           |
| `K14033` | `component-with-parameter`                 | near-miss | An inherited `component1` with a parameter is an overload.                                         |
| `K14033` | `copy-other-count`                         | near-miss | An inherited `copy` with another parameter count.                                                  |
| `K14033` | `copy-other-type`                          | near-miss | A final inherited `copy` with another parameter type.                                              |
| `K14033` | `package-private-member`                   | near-miss | The Java superclass declares a final `component1()` outside the class package.                     |
| `K14033` | `unrelated-member`                         | near-miss | An open member with another name.                                                                  |
| `K14033` | `unrelated-final-member`                   | near-miss | A final member with another name.                                                                  |
| `K14033` | `unresolved-supertype`                     | unknown   | The supertype does not resolve.                                                                    |
| `K14033` | -                                          | gate      | The generated members conflict the same way at every language version.                             |
| `K14033` | `classpath-other-signature`                | binary    | The superclass is `javax.swing.JTextField`, whose `copy` takes no parameters.                      |
| `K14033` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14034` | `own-overload`                             | fires     | A written overload leaves the generated copy in conflict.                                          |
| `K14034` | `open-class-copy`                          | fires     | An open `copy` of a superclass.                                                                    |
| `K14034` | `interface-copy`                           | fires     | A `copy` of an interface.                                                                          |
| `K14034` | `copy-other-type`                          | near-miss | An inherited `copy` with another parameter type.                                                   |
| `K14034` | `unresolved-supertype`                     | unknown   | The supertype does not resolve.                                                                    |
| `K14034` | -                                          | gate      | The generated `copy` has default values at every language version.                                 |
| `K14034` | `classpath-other-signature`                | binary    | The superclass is `javax.swing.JTextField`, whose `copy` takes no parameters.                      |
| `K14034` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14035` | `object`                                   | fires     | An object with no `invoke` is called.                                                              |
| `K14035` | `interface`                                | fires     | An interface with no companion is called.                                                          |
| `K14035` | `object-with-other-members`                | fires     | The object declares members, none of them `invoke`.                                                |
| `K14035` | `companion-without-invoke`                 | fires     | The companion declares no `invoke` and has no supertype.                                           |
| `K14035` | `own-invoke`                               | near-miss | The object declares `operator fun invoke`.                                                         |
| `K14035` | `companion-invoke`                         | near-miss | The companion declares `operator fun invoke`.                                                      |
| `K14035` | `fun-interface`                            | near-miss | A `fun interface` is called with a lambda.                                                         |
| `K14035` | `java-functional-interface`                | near-miss | `Runnable`, a Java interface from the JDK, is called with a lambda.                                |
| `K14035` | `inherited-java-sam-source`                | near-miss | A source interface inherits equivalent generic abstract methods and is called with a function.     |
| `K14035` | `inherited-java-sam-binary`                | binary    | A class-file interface inherits equivalent generic abstract methods and is called with a function. |
| `K14035` | `unresolved-callee`                        | unknown   | The called name does not resolve.                                                                  |
| `K14035` | -                                          | gate      | No language version permits calling an object or interface without `invoke`.                       |
| `K14035` | `classpath-java-interface`                 | binary    | The interface is `java.util.List` from the JDK.                                                    |
| `K14035` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14036` | `other-module`                             | fires     | The subclass is in another build module.                                                           |
| `K14036` | `same-module`                              | near-miss | Both declarations are in one module.                                                               |
| `K14036` | `no-module`                                | unknown   | Neither file has a module assigned.                                                                |
| `K14036` | -                                          | gate      | No language version permits a direct subclass in another module.                                   |
| `K14036` | `classpath-sealed-class`                   | binary    | The sealed class is `kotlin.DeepRecursiveScope` from a JAR.                                        |
| `K14036` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |
| `K14037` | `delegate`                                 | fires     | A body property with a `by` delegate.                                                              |
| `K14037` | `companion-delegate`                       | near-miss | A delegated property of the companion object.                                                      |
| `K14037` | -                                          | unknown   | The rule reads only the property syntax and resolves nothing.                                      |
| `K14037` | -                                          | gate      | No language version permits a delegated property in a value class.                                 |
| `K14037` | -                                          | binary    | The rule reads only the members the value class itself declares.                                   |
| `K14037` | `later-error`                              | recovery  | The fault is reported once and a later error is still reported.                                    |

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
