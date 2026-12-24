---
id: SPC-1750
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-6751, REQ-6752, REQ-6753, REQ-6754, REQ-6755]
---

# Kotlin initialization and construction diagnostics (K24)

## Status

| Metric            | Value                                                                                                  |
| ----------------- | ------------------------------------------------------------------------------------------------------ |
| Theme             | `24` (`initialization-and-construction`, compiler rule)                                                |
| Implemented codes | `5` (`K24001`–`K24005`; severity: `5` errors, `0` warnings)                                            |
| Reserved codes    | `0`                                                                                                    |
| Counterparts      | `5` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                       |
| Gold fixtures     | `12` (`K24001`: 0, `K24002`: 3, `K24003`: 3, `K24004`: 2, `K24005`: 4)                                 |
| Emitting crates   | `vlie-parser` (`analysis/kotlin/class_object.rs`), `vlie-analysis` (`semantic/kotlin/construction.rs`) |

## Scope

Theme `24` covers Kotlin class initialization and construction rules:
`init` blocks in invalid scopes, cyclic constructor delegation,
`super(...)` delegation in enum constructors, supertype initialization
without a primary constructor, and instance member access before the
superclass constructor runs. Five error codes (`K24001` through
`K24005`) are implemented.

## Boundary

- `K24001`, `K24003`, and `K24004` run in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/class_object.rs`), deciding
  from CST structure alone.
- `K24002` and `K24005` run in semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/construction.rs`) as
  structural CST-level graph and name walks over `KT_CLASS_DECL`. A
  constructor delegation graph over one class and name references in
  super-call argument lists are decidable structurally without full
  overload resolution or a constructor super-call CFG. Dropping
  ambiguous-arity edges (`K24002`) and restricting `K24005` to
  super-call arguments trade under-reporting for zero false positives.
  Either structural walk holds only while it keeps zero false positives
  on valid Kotlin code without argument types or constructor
  initialization flow; checks that require argument types or constructor
  initialization flow belong on typed HIR analysis rather than CST
  walks.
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
  for one root cause.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                                          | Level | Lint | Counterpart (`kind.rs`)                                        | Stage             |
| -------- | ------------------------------------------------ | ----- | ---- | -------------------------------------------------------------- | ----------------- |
| `K24001` | `KInitBlockInInvalidContext`                     | Error | none | `kotlinc["ANONYMOUS_INITIALIZER_IN_INTERFACE"]`                | syntax analysis   |
| `K24002` | `KCyclicConstructorDelegation`                   | Error | none | `kotlinc["CYCLIC_CONSTRUCTOR_DELEGATION_CALL"]`                | semantic analysis |
| `K24003` | `KDelegationSuperCallInEnumConstructor`          | Error | none | `kotlinc["DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR"]`         | syntax analysis   |
| `K24004` | `KSupertypeInitializedWithoutPrimaryConstructor` | Error | none | `kotlinc["SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR"]` | syntax analysis   |
| `K24005` | `KInstanceAccessBeforeSuperCall`                 | Error | none | `kotlinc["INSTANCE_ACCESS_BEFORE_SUPER_CALL"]`                 | semantic analysis |

### K24001 InitBlockInInvalidContext

- **Trigger**: `InitBlockContextCheck` visits `KT_INIT_BLOCK` and fires
  when `SyntaxContext::kotlin_init_block_allowed` is `false`. The Kotlin
  declaration stack (`crates/vlie-parser/src/analysis/mod.rs`) sets
  `init_block_allowed` to `false` at the file root, inside interfaces
  (`KT_CLASS_DECL` with `KT_INTERFACE_KW`), and inside `KT_FUN_DECL` /
  `KT_ANONYMOUS_FUN_EXPR`, and to `true` inside non-interface
  `KT_CLASS_DECL`, `KT_OBJECT_DECL`, and `KT_OBJECT_LITERAL`. (REQ-6751)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/class_object.rs`); anchored
  on the `KT_INIT_BLOCK`.
- **Message template**:
  `"An 'init' block is only valid inside a class, object, or companion object. Interfaces and annotation classes cannot have one."`
- **Counterpart**: `kotlinc["ANONYMOUS_INITIALIZER_IN_INTERFACE"]` in
  `kind.rs`.

### K24002 CyclicConstructorDelegation

- **Trigger**: `KotlinCyclicConstructorDelegationCheck` collects a
  `KT_CLASS_DECL`'s primary constructor (if present) and secondary
  constructors, resolves each secondary constructor's `this(...)`
  delegation edge by exact unambiguous argument count, and flags every
  constructor whose delegation walk reaches itself within `ctors.len`
  steps. Classes where any constructor has a default value (`=`) or
  `vararg` parameter are skipped, and edges whose argument count matches
  more than one constructor are dropped. (REQ-6752)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/construction.rs`); anchored
  on each participating constructor's `KT_CONSTRUCTOR_DELEGATION_CALL`.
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
  (`crates/vlie-parser/src/analysis/kotlin/class_object.rs`); anchored
  on the `KT_CONSTRUCTOR_DELEGATION_CALL`.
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
  (`crates/vlie-parser/src/analysis/kotlin/class_object.rs`); anchored
  on each offending `KT_DELEGATION_SPECIFIER`.
- **Message template**:
  `"A supertype is initialized here, but the class has no primary constructor. Add a primary constructor, or initialize the supertype from each secondary constructor with 'super(...)'."`
- **Counterpart**:
  `kotlinc["SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR"]` in
  `kind.rs`.

### K24005 InstanceAccessBeforeSuperCall

- **Trigger**: `KotlinInstanceAccessBeforeSuperCallCheck` collects a
  `KT_CLASS_DECL`'s own instance member names (primary-constructor
  `val`/`var` properties and direct `KT_CLASS_BODY` properties and
  functions, excluding companion-object and nested-class members) and
  walks two argument lists: the class header's supertype-initializer
  `KT_VALUE_ARG_LIST` (when the class has an explicit or implicit
  primary constructor) and each secondary constructor's `super(...)`
  `KT_VALUE_ARG_LIST` (`this(...)` delegations are not scanned). It
  flags each bare `KT_NAME_EXPR` or explicit `this.name` (`KT_DOT_EXPR`
  with `KT_THIS_EXPR` receiver) matching a collected member name that is
  not shadowed by the constructor's own parameters or by local bindings
  introduced inside the argument subtree (`KT_BLOCK` `val`/`var` and
  destructuring declarations, `KT_LAMBDA_EXPR` explicit parameters,
  destructuring, or implicit `it`, and `KT_FOR_STMT` loop variables).
  (REQ-6755)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/construction.rs`); anchored
  on the offending `KT_NAME_EXPR` or `KT_NAME_REF`.
- **Message template**:
  `"Cannot access '{0}' before the instance is initialized (before the super constructor call). Reorder so the super call runs first."`
- **Counterpart**: `kotlinc["INSTANCE_ACCESS_BEFORE_SUPER_CALL"]` in
  `kind.rs`.

## Failure paths

- `K24001`, `K24003`, and `K24004`: syntax checks leave the CST intact
  so sibling declarations and bodies continue through HIR lowering and
  semantic analysis.
- `K24002`: each walk is bounded by `ctors.len` steps and stops on
  finding a cycle, reporting once per participating constructor without
  looping.
- `K24005`: flags each offending member reference independently and
  continues descending into receiver chains and nested scopes.
