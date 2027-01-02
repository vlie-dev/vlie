---
id: SPC-1750
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-6751, REQ-6752, REQ-6753, REQ-6754, REQ-6755]
---

# Kotlin initialization and construction diagnostics (K24)

## Status

| Metric            | Value                                                                                                                                  |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `24` (`initialization-and-construction`, compiler rule)                                                                                |
| Implemented codes | `5` (`K24001`–`K24005`; severity: `5` errors, `0` warnings)                                                                            |
| Reserved codes    | `0`                                                                                                                                    |
| Counterparts      | `5` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                       |
| Gold fixtures     | `38` fixtures in the theme directory                                                                                                   |
| Emitting crates   | `vlie-syntax-check-kotlin` (`class_object.rs`), `vlie-analysis-inheritance-kotlin` (`semantic/construction.rs`, `hir/construction.rs`) |

## Scope

Theme `24` covers Kotlin class initialization and construction rules:
`init` blocks in invalid scopes, cyclic constructor delegation,
`super(...)` delegation in enum constructors, supertype initialization
without a primary constructor, and instance member access before the
superclass constructor runs. Five error codes (`K24001` through
`K24005`) are implemented.

## Boundary

- `K24001`, `K24003`, and `K24004` run in syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/class_object.rs`),
  deciding from CST structure alone.
- `K24002` runs in semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/construction.rs`)
  as a structural CST-level graph over the declarations. An edge is
  dropped when more than one constructor has the matching arity.
  `K24005` runs in HIR analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/hir/construction.rs`).
  It reads lexical bindings and resolved receivers at the source sites
  in super-call arguments.
- Cross-stage single ownership: when two stages can detect the same
  Kotlin condition, one canonical check (normally the earlier structural
  syntax-analysis check) owns the diagnostic and later stages stay
  silent so one root cause produces one diagnostic and redundant
  later-stage detectors are not kept. Under this invariant, `K24001` is
  the sole detector for `init` blocks in invalid contexts (`init` blocks
  inside `value` classes are owned separately by `K14024`
  ValueClassInvalidMember in theme `14`), and `K24003` owns the
  CST-decidable enum `super(...)` rule alongside the general super-call
  rules in theme `13` (`K13012`, `K13019`). Ownership stays in the
  earlier stage only while that structural check covers the condition
  soundly without missing shapes that require a later stage, and while
  cross-stage suppression stays consistent so no input fires two codes
  for one root cause that kotlinc reports once. kotlinc reports both
  `K24003` and `K13019` for `super(...)` in an enum class with a primary
  constructor.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                                          | Level | Lint | Counterpart (`kind.rs`)                                        | Stage             |
| -------- | ------------------------------------------------ | ----- | ---- | -------------------------------------------------------------- | ----------------- |
| `K24001` | `KInitBlockInInvalidContext`                     | Error | none | `kotlinc["ANONYMOUS_INITIALIZER_IN_INTERFACE"]`                | syntax analysis   |
| `K24002` | `KCyclicConstructorDelegation`                   | Error | none | `kotlinc["CYCLIC_CONSTRUCTOR_DELEGATION_CALL"]`                | semantic analysis |
| `K24003` | `KDelegationSuperCallInEnumConstructor`          | Error | none | `kotlinc["DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR"]`         | syntax analysis   |
| `K24004` | `KSupertypeInitializedWithoutPrimaryConstructor` | Error | none | `kotlinc["SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR"]` | syntax analysis   |
| `K24005` | `KInstanceAccessBeforeSuperCall`                 | Error | none | `kotlinc["INSTANCE_ACCESS_BEFORE_SUPER_CALL"]`                 | HIR analysis      |

### K24001 InitBlockInInvalidContext

- **Trigger**: `InitBlockContextCheck` visits `KT_INIT_BLOCK` and fires
  when `SyntaxContext::kotlin_init_block_allowed` is `false`. The Kotlin
  declaration stack
  (`crates/syntax/vlie-syntax/src/analysis/context.rs`) sets
  `init_block_allowed` to `false` at the file root, inside interfaces
  (`KT_CLASS_DECL` with `KT_INTERFACE_KW`), and inside non-member
  executable or statement scopes (`KT_FUN_DECL`,
  `KT_ANONYMOUS_FUN_EXPR`, `KT_GETTER`, `KT_SETTER`,
  `KT_SECONDARY_CONSTRUCTOR`, `KT_LAMBDA_EXPR`, and `KT_BLOCK`), and to
  `true` inside non-interface `KT_CLASS_DECL`, `KT_OBJECT_DECL`, and
  `KT_OBJECT_LITERAL`. (REQ-6751)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/class_object.rs`);
  anchored on the `KT_INIT_BLOCK`.
- **Message template**:
  `"An 'init' block is only valid inside a class, object, or companion object. Interfaces and annotation classes cannot have one."`
- **Counterpart**: `kotlinc["ANONYMOUS_INITIALIZER_IN_INTERFACE"]` in
  `kind.rs`.

### K24002 CyclicConstructorDelegation

- **Trigger**: `KotlinCyclicConstructorDelegationCheck` collects a
  `KT_CLASS_DECL`'s primary constructor (if present) and secondary
  constructors, resolves each secondary constructor's `this(...)`
  delegation edge by exact unambiguous argument count, and flags every
  constructor whose chain reaches a cycle, including calls leading into
  the cycle. Arity lookup and the iterative chain walk shared with
  `K09009` take linear time and space in the number of constructors.
  Classes where any constructor has a default value (`=`) or `vararg`
  parameter are skipped. Edges with a missing argument list during
  recovery or whose count matches more than one constructor are dropped.
  (REQ-6752)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/construction.rs`);
  anchored on each participating constructor's
  `KT_CONSTRUCTOR_DELEGATION_CALL`.
- **Message template**:
  `"Cyclic constructor delegation: these constructors delegate to each other. Break the cycle so one constructor delegates to the primary."`
- **Counterpart**: `kotlinc["CYCLIC_CONSTRUCTOR_DELEGATION_CALL"]` in
  `kind.rs`.

### K24003 DelegationSuperCallInEnumConstructor

- **Trigger**: `DelegationSuperCallInEnumConstructor` visits each `enum`
  `KT_CLASS_DECL` and flags every `KT_SECONDARY_CONSTRUCTOR` in its
  `KT_CLASS_BODY` whose `KT_CONSTRUCTOR_DELEGATION_CALL` contains a
  `KT_SUPER_KW` token. (REQ-6753)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/class_object.rs`);
  anchored on the `KT_CONSTRUCTOR_DELEGATION_CALL`.
- **Message template**:
  `"An enum constructor cannot delegate to a superclass constructor with 'super'. Delegate to another enum constructor with 'this(...)', or remove the 'super' call."`
- **Counterpart**:
  `kotlinc["DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR"]` in `kind.rs`.

### K24004 SupertypeInitializedWithoutPrimaryConstructor

- **Trigger**: `SupertypeInitializedWithoutPrimaryConstructor` visits
  each non-interface `KT_CLASS_DECL` that has no
  `KT_PRIMARY_CONSTRUCTOR` child and at least one
  `KT_SECONDARY_CONSTRUCTOR` in its `KT_CLASS_BODY`, and flags every
  `KT_DELEGATION_SPECIFIER` in `KT_SUPER_TYPE_LIST` that carries a
  `KT_VALUE_ARG_LIST`. Classes with no constructors have an implicit
  primary constructor and are not flagged; interfaces and
  `KT_OBJECT_DECL` declarations are excluded. (REQ-6754)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/class_object.rs`);
  anchored on each offending `KT_DELEGATION_SPECIFIER`.
- **Message template**:
  `"A supertype is initialized here, but the class has no primary constructor. Add a primary constructor, or initialize the supertype from each secondary constructor with 'super(...)'."`
- **Counterpart**:
  `kotlinc["SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR"]` in
  `kind.rs`.

### K24005 InstanceAccessBeforeSuperCall

- **Trigger**: `KotlinInstanceAccessBeforeSuperCallCheck` visits
  `KT_CLASS_DECL`, `KT_OBJECT_DECL` and `KT_OBJECT_LITERAL`, collects
  the names of its own instance members (primary-constructor `val`/`var`
  properties and direct `KT_CLASS_BODY` properties and functions,
  excluding the members of companion objects and nested classes) and
  walks the `KT_VALUE_ARG_LIST`s that are evaluated before the
  superclass constructor runs: those of the supertype initializers in
  the header, and those of each secondary constructor's `super(...)` and
  `this(...)`. It flags a name that reads a collected member there.
  (REQ-6755)
- **Names**: A bare `KT_NAME_EXPR` and a `name` after `this` or
  `this@Class` are read. A bare name is silent when a parameter of the
  constructor or a local binding of the argument (a `val`/`var`,
  destructuring, function or loop variable, each within its scope) has
  it, and when a declaration around the class, a companion object in
  reach, that of a superclass included, a static member of a Java
  superclass, an import or a declaration of the package could be what it
  names. A call to a resolved local-class constructor is also silent.
- **`this`**: A `this` without a label is silent where it denotes
  another instance: a companion object of the class or of a superclass,
  the instance around an inner class, an object or a literal, or the
  receiver of an extension function or lambda around the declaration.
  `this@Class` always denotes the declaration of that name.
- **Object literals in an argument**: A bare name inside the literal is
  flagged unless the literal declares it or a supertype of the literal
  has it. `equals`, `hashCode` and `toString` belong to the literal. A
  supertype that doesn't resolve silences the name. The identity of the
  initializing class is looked up at its declaration site, including
  body-local classes and anonymous objects, independently of the body
  containing the read.
- **Lambdas and local declarations in an argument**: The resolved
  binding and function literal's receiver determine the referenced
  instance. A receiverless lambda can read the class's unfinished
  instance. A resolved implicit `it` parameter is a lexical binding; a
  lambda with zero parameters or more than one has no implicit parameter
  of its own. A local declaration that enters scope after the class or
  belongs to a sibling scope cannot hide its instance member. A lambda
  passed to an unresolved call or anonymous-object constructor has no
  established receiver. The unresolved lambda scopes are shared across
  candidate reads in a body and its captured scopes. An explicit
  `this@Class` is flagged.
- **Stage and range**: HIR analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/hir/construction.rs`);
  anchored on the offending `KT_NAME_EXPR` or `KT_NAME_REF`.
- **Message template**:
  `"Cannot access '{0}' before the instance is initialized (before the super constructor call). Reorder so the super call runs first."`
- **Counterpart**: `kotlinc["INSTANCE_ACCESS_BEFORE_SUPER_CALL"]` in
  `kind.rs`.

### Conditions

The table lists the implemented rule conditions and their fixture
targets (`REQ-3435`, `REQ-9433`). A dash records why a kind is
inapplicable.

| Code     | Condition                       | Kind        | What the fixture shows                                                                                                                                                            |
| -------- | ------------------------------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K24001` | -                               | `binary`    | The relevant initializer, constructor, or own instance member is declared in the same source class.                                                                               |
| `K24001` | -                               | `gate`      | The construction rule is independent of the configured Kotlin language version.                                                                                                   |
| `K24001` | -                               | `unknown`   | The rule reads local CST structure rather than resolved types or symbols.                                                                                                         |
| `K24001` | `class-and-object-initializers` | `near-miss` | A class, object, companion and anonymous object may have initializers.                                                                                                            |
| `K24001` | `file-initializer`              | `fires`     | The file root cannot contain an anonymous initializer. Kotlinc diagnoses malformed top-level syntax, while Vlie retains the invalid initializer as a CST node and reports K24001. |
| `K24001` | `interface-initializer`         | `fires`     | An anonymous initializer inside an interface reports once.                                                                                                                        |
| `K24001` | `sibling-class`                 | `recovery`  | An invalid interface initializer leaves the following class initializer valid.                                                                                                    |
| `K24002` | -                               | `binary`    | The relevant initializer, constructor, or own instance member is declared in the same source class.                                                                               |
| `K24002` | -                               | `gate`      | The construction rule is independent of the configured Kotlin language version.                                                                                                   |
| `K24002` | -                               | `unknown`   | The rule reads local CST structure rather than resolved types or symbols.                                                                                                         |
| `K24002` | `acyclic-delegation`            | `near-miss` | A chain terminating at the primary constructor is legal.                                                                                                                          |
| `K24002` | `ambiguous-arity`               | `near-miss` | Constructors of identical arity with different parameter types can delegate without forming a cycle.                                                                              |
| `K24002` | `default-and-vararg`            | `near-miss` | Default arguments and varargs prevent unique arity-based delegation; an acyclic chain remains silent.                                                                             |
| `K24002` | `malformed-delegation`          | `recovery`  | A missing argument list produces no constructor edge.                                                                                                                             |
| `K24002` | `report-once`                   | `recovery`  | Each constructor in a cycle reports once; the remaining edges are checked.                                                                                                        |
| `K24002` | `self-delegation`               | `fires`     | A secondary constructor delegates to itself.                                                                                                                                      |
| `K24002` | `tail-enters-cycle`             | `fires`     | A chain leading into a cycle reports each delegation once, even when the cycle was analyzed from another constructor.                                                             |
| `K24002` | `three-constructor-cycle`       | `fires`     | Three uniquely identified constructor arities form a cycle; each edge reports once.                                                                                               |
| `K24002` | `two-constructor-cycle`         | `fires`     | Two uniquely identified constructor arities form a cycle.                                                                                                                         |
| `K24003` | -                               | `binary`    | The relevant initializer, constructor, or own instance member is declared in the same source class.                                                                               |
| `K24003` | -                               | `gate`      | The construction rule is independent of the configured Kotlin language version.                                                                                                   |
| `K24003` | -                               | `unknown`   | The rule reads local CST structure rather than resolved types or symbols.                                                                                                         |
| `K24003` | `class-super`                   | `near-miss` | A non-enum secondary constructor may delegate to super.                                                                                                                           |
| `K24003` | `enum-super-arguments`          | `fires`     | An enum secondary constructor delegates with arguments.                                                                                                                           |
| `K24003` | `enum-super`                    | `fires`     | An enum secondary constructor delegates to super.                                                                                                                                 |
| `K24003` | `enum-this`                     | `near-miss` | An enum secondary constructor delegates to another constructor with this.                                                                                                         |
| `K24003` | `report-once`                   | `recovery`  | The invalid delegation is reported once and the enum body remains intact.                                                                                                         |
| `K24004` | -                               | `gate`      | The construction rule is independent of the configured Kotlin language version.                                                                                                   |
| `K24004` | -                               | `unknown`   | The rule reads local CST structure rather than resolved types or symbols.                                                                                                         |
| `K24004` | `binary-supertype`              | `binary`    | The same syntax rule sees a superclass from the JDK.                                                                                                                              |
| `K24004` | `empty-supertype-initializer`   | `fires`     | Supertype initialization with an empty argument list is invalid without a primary constructor.                                                                                    |
| `K24004` | `explicit-primary`              | `near-miss` | An explicit primary constructor allows the supertype initializer.                                                                                                                 |
| `K24004` | `implicit-primary`              | `near-miss` | Absence of constructors leaves an implicit primary constructor.                                                                                                                   |
| `K24004` | `report-once`                   | `recovery`  | The supertype initializer reports once and the secondary constructor stays parsed.                                                                                                |
| `K24004` | `supertype-initializer`         | `fires`     | Supertype initialization with arguments is invalid without a primary constructor.                                                                                                 |
| `K24005` | -                               | `binary`    | The accessed member is in the source declaration; a library supertype can only silence the rule.                                                                                  |
| `K24005` | -                               | `gate`      | The construction rule is independent of the configured Kotlin language version.                                                                                                   |
| `K24005` | -                               | `unknown`   | An unresolved supertype or receiving call can leave a binding unknown.                                                                                                            |
| `K24005` | `after-super`                   | `near-miss` | Instance member access after superclass initialization is valid.                                                                                                                  |
| `K24005` | `companion-member`              | `near-miss` | A companion object member is available to a superclass initializer because it is not an instance member.                                                                          |
| `K24005` | `destructuring-shadow`          | `near-miss` | A destructured local shadows a member inside the super arguments.                                                                                                                 |
| `K24005` | `explicit-this`                 | `fires`     | An explicit this-qualified property is read before super.                                                                                                                         |
| `K24005` | `other-this`                    | `near-miss` | An unlabeled this denotes an outer instance or a companion object.                                                                                                                |
| `K24005` | `object-header`                 | `fires`     | The header of an object reads an instance property in supertype arguments.                                                                                                        |
| `K24005` | `object-literal-inherited`      | `near-miss` | An object literal in the arguments reads a member that it inherits.                                                                                                               |
| `K24005` | `object-literal-supertype`      | `fires`     | An object literal in the arguments reads a member that none of its supertypes has.                                                                                                |
| `K24005` | `object-outer-name`             | `near-miss` | An object header reads a name that the object does not declare.                                                                                                                   |
| `K24005` | `header-member`                 | `fires`     | The class header accesses an instance property in supertype arguments.                                                                                                            |
| `K24005` | `lambda-shadow`                 | `near-miss` | A lambda parameter shadows a member inside the super arguments.                                                                                                                   |
| `K24005` | `receiverless-lambda`           | `fires`     | A lambda without a receiver reads the instance before its superclass call.                                                                                                        |
| `K24005` | `lexical-binding`               | `fires`     | Later and unrelated local declarations do not hide an unavailable instance member.                                                                                                |
| `K24005` | `implicit-parameter-binding`    | `fires`     | Implicit `it` in a one-parameter lambda binds its parameter, while a receiverless zero-parameter lambda reads the member.                                                         |
| `K24005` | `local-constructor-binding`     | `near-miss` | A local class constructor answers a same-named instance function in delegation arguments.                                                                                         |
| `K24005` | `local-object-identity`         | `fires`     | A nested object literal in a local class header reads the initializing class, while its own member or a captured binding remains available.                                       |
| `K24005` | `local-shadow`                  | `near-miss` | A local declaration shadows a member in the super arguments.                                                                                                                      |
| `K24005` | `loop-and-implicit-it-shadow`   | `near-miss` | A loop parameter and implicit lambda parameter shadow members inside supertype arguments.                                                                                         |
| `K24005` | `primary-parameter`             | `near-miss` | A primary constructor parameter is available in the class header.                                                                                                                 |
| `K24005` | `report-once`                   | `recovery`  | The invalid member read reports once without preventing analysis of the rest of the constructor.                                                                                  |
| `K24005` | `secondary-function`            | `fires`     | A secondary constructor calls an instance function in super arguments.                                                                                                            |
| `K24005` | `secondary-member`              | `fires`     | A secondary constructor accesses an instance property in super arguments.                                                                                                         |
| `K24005` | `secondary-parameter`           | `near-miss` | A secondary constructor parameter shadows a property.                                                                                                                             |

## Failure paths

- `K24001`, `K24003`, and `K24004`: syntax checks leave the CST intact
  so sibling declarations and bodies continue through HIR lowering and
  semantic analysis.
- `K24002`: each constructor is entered and finished at most once in the
  graph walk, which reports once per constructor whose chain reaches a
  cycle.
- `K24005`: flags each offending member reference independently and
  continues descending into receiver chains and nested scopes.
