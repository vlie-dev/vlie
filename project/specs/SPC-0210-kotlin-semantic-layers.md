---
id: SPC-0210
artifact: spec
status: live
revised: 2026-12-30
states: [REQ-1220, REQ-1221, REQ-1222, REQ-1112]
---

# Kotlin semantic front-end layers

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** — all eight Kotlin semantic front-end layers (L1–L8) are live for sound-subset Kotlin analysis                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Owning crates / modules | `vlie-binary-archives` (`kotlin_stdlib.rs`), `vlie-metadata-kotlin` (`kotlin_metadata/`, `kotlin_builtins.rs`), `vlie-declaration-index` (`decl_provider.rs`), `vlie-item-tree` (`expect_actual.rs`, `collector/kotlin/`), `vlie-hir-lower-kotlin` (`lower/lower_kotlin/`, `lower/class_init.rs`), `vlie-hir-queries` (`flow.rs`), `vlie-name-resolution` (`resolve/`, `constant.rs`, `constant/kotlin.rs`), `vlie-inference-bodies` (`lib.rs`, `worklist_walk.rs`, `expr/`), `vlie-inference-constraints-kotlin` (`lib.rs`, `policy.rs`, `reduction.rs`, `resolution.rs`), `vlie-inference-constraints` (`constraints/`, `session.rs`), `vlie-inference-overload-applicability` (`call_constraints/`), `vlie-inference-member-attribution` (`member_access_and_type_resolution.rs`), `vlie-inference-call-completion` (`kotlin_call_postponed.rs`), `vlie-inference-call-selection` (`kotlin_call_selection.rs`, `delegate_operator_selection.rs`), `vlie-inference-expressions` (`iteration_and_component_conventions.rs`, `delegate_contract_attribution.rs`, `statement_attribution.rs`), `vlie-inference-candidate-mapping` (`setter_access.rs`), `vlie-inference-flow-attribution` (`when_facts.rs`), `vlie-inference-context` (`context/`, `pcla/`, `refinements/`), `vlie-inference-flow-facts` (`graph.rs`, `inference_flow.rs`), `vlie-cfg-model` (`builder.rs`, `dataflow.rs`, `liveness.rs`), `vlie-cfg-queries` (`unused_locals.rs`, `flow_diagnostics.rs`, `exhaustiveness.rs`), `vlie-syntax-check-kotlin` (`version_gates.rs`), `vlie-analysis-declarations-kotlin`, `vlie-analysis-inheritance-kotlin` (`semantic/`), `vlie-analysis-hir-kotlin` (`hir/`) |

## Scope

This specification defines the eight semantic front-end layers (L1–L8)
that Kotlin diagnostic themes depend on and documents what each layer
provides in the current codebase. Individual diagnostic rules and cards
live in the Kotlin diagnostics catalog (`SPC-1500`) and its per-theme
specifications, Kotlin scripts in `SPC-0215`, and cross-layer error
recovery in `SPC-0200`.

## Boundary

Callers access each layer through its public traits, Salsa queries, and
data structures. Dependencies follow the crate hierarchy in `SPC-0100`.

Kotlin type inference computes smart casts on the graph of value facts
built during the forward HIR walk (`SPC-0560`). The structural HIR graph
supports pre-resolution capture analysis. Type inference specializes its
edges with typed match coverage, invocation bounds and normal completion
information, and the CFG layer materializes diagnostic operation blocks
from the shared control instructions and typed facts. The dependency
check in `tests/crates/vlie-testsuite/tests/it/crate_graph.rs` prevents
`vlie-inference-bodies` from depending on `vlie-cfg-queries`
(`REQ-7900`).

## Behaviour

### Front-end layer inventory (L1–L8)

| Layer                               | Current entry points                                                                                                                                                                                                                                                                    | Current implementation state                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| L1: Name and member resolution      | `vlie-name-resolution::resolve` (`resolve_name_in_body`, `resolve_path`), `vlie-inference-member-attribution` (`member_access_and_type_resolution.rs`), `vlie-inference-call-selection` (`delegate_operator_selection.rs`)                                                              | Resolves locals, parameters, implicit receivers, class members, top-level items, and imports; emits `K06004`–`K06017` including convention calls (`K06015`), `when` enum/sealed shorthand (`K06016`), and context parameters (`K06017`)                                                                                                                                                                                                          |
| L2: Stdlib and library metadata     | `vlie-binary-archives::detect_kotlin_stdlib`, `vlie-metadata-kotlin::{kotlin_metadata, kotlin_builtins}`, `vlie-declaration-index::KotlinBuiltinDecl`                                                                                                                                   | Stdlib JAR auto-detection (`$KOTLIN_STDLIB`, `$KOTLIN_HOME`, `kotlinc` on `$PATH`, common roots) with deterministic numeric-version (`stdlib_in_dir`) and sorted-directory (`search_stdlib`) selection, `MemberKind::Property` bytecode mapping (`REQ-9890`), and `@Metadata` / `.kotlin_builtins` decoding are live                                                                                                                             |
| L3: Type inference                  | `vlie_inference_constraints_kotlin::KotlinPolicy`, `vlie-inference-bodies` (`worklist_walk.rs`, `expr/`, `call_entry.rs`), `vlie-inference-call-completion` (`kotlin_call_postponed.rs`), `vlie-inference-overload-applicability` (`call_constraints/`)                                 | Drives themes 08–12, 18, and 23; supports builder inference via `TypeKind::InferVar` (`InferVarFlavour::BuilderReceiver`), `InferenceContext::lambda_receiver_scopes`, and delegated properties (`K16006`, `K16007`, `K16014`–`K16017`); `KotlinPolicy` owns its reduction and resolution in `vlie-inference-constraints-kotlin` (`reduction.rs`, `resolution.rs`), using the neutral `vlie-inference-constraints` crate                         |
| L4: Visibility                      | `vlie-declaration-resolution` (`resolve/shared.rs::is_visible`, `import_map.rs`), `vlie-inference-member-attribution` (`member_access_and_type_resolution.rs`), `vlie-inference-candidate-mapping` (`setter_access.rs`), `vlie-analysis-declarations-kotlin` (`semantic/visibility.rs`) | Checks declaration-header exposure (`K04001`) and hidden types in declarations (`K04004`) in semantic analysis, use-site access (`K04002`, `K04003`, `K04004`) during inference, and imports of private declarations (`K04002`) in the import map                                                                                                                                                                                                |
| L5: CFG and dataflow                | `vlie-cfg-queries::{cfg, definite_assignment, final_write_violations, flow_diagnostics}`                                                                                                                                                                                                | Provides reachability, definite assignment, reassignment of a `val` local or a parameter (`K21001`, `K21002`), missing/disallowed returns (`K20001`, `K19009`), non-local jumps (`K19010`, `K19011`), and `tailrec` in `try` (`KTailRecursionInTry`); smart casts and writes to a read-only property, field, enum entry or implicit `it` (`K21002`, `vlie-inference-candidate-mapping/src/setter_access.rs`) run in L3 (`vlie-inference-bodies`) |
| L6: Inheritance and overrides       | `vlie-analysis-inheritance-kotlin` (`semantic/inheritance.rs`, `semantic/expansive_inheritance.rs`)                                                                                                                                                                                     | Implements `K13001`–`K13010` and theme 14 class-kind checks (`K14025`, `K14026`, `K14028`, `K14029`, `K14033`, `K14034`, `K14036`) over the override table of source and class-file supertypes (`SPC-1640`)                                                                                                                                                                                                                                      |
| L7: Constant evaluation             | `vlie-item-tree::AnnotationArgument` (`enum_constant`), `vlie-name-resolution::constant` (`constant/kotlin.rs`)                                                                                                                                                                         | Reads enum constants for `K15001` from source annotation bodies and binary annotation values; evaluates literals, `const val` properties, built-in operators and members, numeric limits, unsigned arithmetic, comparisons, bitwise functions, and explicit conversions.                                                                                                                                                                         |
| L8: Multiplatform `expect`/`actual` | `vlie-item-tree` (`expect_actual.rs::workspace_expect_actual_index`), `vlie_core::kmp::classify_source_set`                                                                                                                                                                             | Indexes each shared file once under its declaring source set and matches declarations by package, enclosing classes and signature across transitive source-set edges, including actual type aliases and the members they fulfill. Navigation uses the same match after normalizing imports and type annotations. Synthetic enum members do not participate. Paths supply source-set classification.                                              |

### Implemented layer capabilities

- Kotlin library extension calls use the implicit receivers in tower
  order when no receiver is written. Kotlin call selection compares
  applicable candidates in the first viable scope level, using the
  Kotlin candidate model in `vlie-inference-candidate-mapping`
  (`kotlin_call_candidate.rs`, SPC-0550). A level is viable when a
  candidate takes the arguments' declared types. Only when no level is
  does selection search the levels again with the types that unstable
  smart casts give the arguments (SPC-1680). The candidate must accept
  the arguments, accounting for defaults and varargs. For a library
  candidate, metadata supplies parameter names, default flags, and
  vararg positions. The value-parameter mapping aligns positional and
  named arguments with the types checked for applicability and allows
  omitted defaulted parameters. Explicit and implicit receivers match
  using the target platform's type mapping. Binary top-level library
  callables are filtered by the reading file's Kotlin API version during
  package lookup (`SPC-0720`).
- **Convention operators (L1)**: `lookup_operator`
  (`crates/infer/vlie-inference-call-selection/src/delegate_operator_selection.rs`)
  resolves `getValue`, `setValue`, and `provideDelegate` over the
  receiver's member closure and in-scope extensions, reporting
  `K06015 ConventionCallAmbiguity` when multiple arity-applicable
  receiver-closure candidates exist.
  `crates/infer/vlie-inference-call-selection/src/invoke_modifier_checks.rs`
  reuses `lookup_operator` for `for`-loop (`iterator`/`hasNext`/`next`)
  and destructuring (`componentN`) conventions.
- **Context-sensitive `when` resolution (L1)**: with
  `ContextSensitiveResolutionUsingExpectedType` enabled, `when` arms
  resolve bare enum constants and singleton object leaves through
  transitive sealed subtype edges against the subject's expected type.
  An ordinary value already compatible with that type wins (`K06016`,
  REQ-8525). A bare name after `is`, or on the right of `==`, that
  ordinary resolution doesn't find resolves the same way against the
  operand's type.
- **Context parameters (L1)**: `FunctionItem` and `PropertyItem` retain
  `context_params` collected from `KT_CONTEXT_RECEIVER_LIST`;
  `check_ambiguous_context_argument` inspects the enclosing function's
  parameters (`K06017`).
- **Builder inference (L3)**: A builder variable is represented as
  `TypeKind::InferVar` with `InferVarFlavour::BuilderReceiver`
  (canonically `NotNull` and absorbing until solved). Builder lambdas
  bind their receiver `this` through
  `InferenceContext::lambda_receiver_scopes`, and method lookup records
  constraints solved by LUB (`K10003`–`K10005`).
- **Member delegated-property contract (L3)**: the initialization body
  of a class (`function_body` at `FunctionLoc::class_init`) declares
  each delegated property as a `Stmt::Let` with its delegate, so
  inference checks a member's delegate as a local's with
  `check_delegate_contract` and reports `K16007`, `K16016` and `K16017`.
- **Class instantiation, enum comparison, jumps, and construction checks
  (L1/L5/L6)**:
- `K14031 AbstractClassInstantiated` and
  `K14032 SealedClassInstantiated` fire when Kotlin call selection
  reaches the class constructor, including package-qualified calls whose
  source or binary top-level functions do not answer the call
  (`SPC-0550`).
- `K14033` and `K14034` read the override table (`SPC-1640`);
  `K14030 IncompatibleEnumComparison` runs in
  `crates/infer/vlie-inference-expressions/src/statement_attribution.rs`.
- `K19009 ReturnNotAllowed` uses a `Frame::LocalFunction` boundary in
  `crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`.
- `K24005 InstanceAccessBeforeSuperCall` runs as a structural check in
  `crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/construction.rs`.
- **Module boundaries**: `vlie_salsa::ModuleAssignments` backs
  `K14036 SealedInheritorInDifferentModule`; when either compared file
  has an unknown module, the check emits nothing (`REQ-1112`). See
  `SPC-0150` for the `ModuleAssignments` dual-populator contract
  (`bootstrap_workspace` from `.vlie/project.json`/convention roots and
  gold `// MODULE: <id>` markers, `REQ-7904`, `REQ-1111`).
- **Version gates**:
  `crates/syntax/vlie-syntax-check-kotlin/src/version_gates.rs`
  implements `K27005`, `K27006`, `K27009` and `K27018` (`WhenGuard`,
  `ContextReceiver`, `NestedTypeAlias`, and `NameBasedDestructuring`),
  and `feature_gates.rs` implements `K27011` and `K27014`–`K27017`
  (`MultiDollarInterpolation`, `ExplicitBackingField`, `LocalTypeAlias`,
  `CollectionLiteral`, `ContractSyntax`). `vlie-cfg-queries` implements
  `K27013` (`BreakContinueInInlineLambda`).

### Soundness shipping rule

A reserved Kotlin diagnostic card ships only once its emitter produces
no false positives on valid code (`REQ-1220`). Where a reserved card has
a sound structural or receiver-less use-site subset, that subset ships
first while unmodeled facets stay silent (`REQ-1221`). Every shipped
sound-subset diagnostic must carry clean-negative gold fixtures proving
skipped or unmodeled forms stay silent (for example,
`tests/diagnostics/kotlin/12-nullability/UnsafeCall_member-val-guarded.kt`),
and regenerating the full gold suite after adding a check must produce
zero collateral changes. Revisit this policy if users report that silent
false-negative gaps in shipped sound-subset diagnostics cost more than
occasional false positives. `K06NNN MissingStdlibClass` is permanently
reserved and must never be emitted, because a valid project
configuration always supplies the Kotlin standard library (`REQ-1222`).

## Failure paths

Malformed inputs, unresolved symbols, and missing classpath entries
degrade gracefully via error sentinel values and targeted diagnostics
without panicking. Salsa cancellation unwinds cleanly across query
boundaries, and the analysis driver isolates panics at diagnostic stage
and unit boundaries (`SPC-0240`).
