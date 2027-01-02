---
id: SPC-0590
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-2416,
    REQ-2417,
    REQ-2418,
    REQ-2419,
    REQ-2420,
    REQ-2421,
    REQ-2422,
    REQ-2423,
    REQ-2424,
    REQ-2425,
    REQ-2470,
    REQ-2471,
    REQ-2472,
    REQ-2473,
    REQ-2474,
    REQ-2475,
  ]
---

# Constraint inference re-derivation inventory and verification protocol

## Status

| Property                 | Value                                                                                                                                                                                                                                                                          |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state     | **Implemented** (29-behavior regression inventory, single-entry-point constraint inference, and verification protocol)                                                                                                                                                         |
| Owning crate and modules | `vlie-inference-constraints` (`src/`), `vlie-inference-overload-applicability` (`solve/mod.rs`), `vlie-inference-member-attribution` (`overload.rs`), `vlie-inference-receiver-lookup` (`lib.rs`), `vlie-type-hierarchy` (`supertypes/mod.rs`), `vlie-salsa` (`core_types.rs`) |

All 29 inventory behaviors are implemented in the constraint engine
(`SPC-0570`, `SPC-0580`), covering capture conversion, `throws`
inference, target-contradiction attribution, and
`parameterized_supertypes` memoization, with every call site entering
through `crates/infer/vlie-inference-type-attribution/src/lib.rs`.

## Scope

This specification records the 29 regression-inventory behaviors
preserved by the constraint engine (`SPC-0570`), each paired with its
corpus witness; the key mechanisms implementing them; the
single-entry-point invariant; and the verification protocol required for
inference changes. It is a child of `SPC-0570`.

## Boundary

- Each inventory behavior lands with a fail-before/pass-after test
  (`vlie-inference-bodies` unit test where the JDK-free `TestDb` harness
  suffices, or a diagnostics gold fixture otherwise) plus corpus
  verification (`REQ-2470`).
- Behavioral specifications for the engine itself live in `SPC-0570` and
  `SPC-0580`; this record owns the regression inventory and verification
  rules.

## Behaviour

### Re-derivation inventory

| #   | Behavior                                                                                                                     | Witness                                                                                      |
| --- | ---------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| 1   | Vararg element binding; direct-array-pass (JLS §15.12.4.2)                                                                   | `Stream.of(anArray)`                                                                         |
| 2   | Vararg arity in most-specific comparison                                                                                     | vavr 59 to 47                                                                                |
| 3   | Class-level type-parameter substitution on explicit receiver                                                                 | none recorded                                                                                |
| 4   | Bare self-call substitutes `E` with itself, not `Error` (`REQ-2422`)                                                         | disruptor `publishEvents`                                                                    |
| 5   | Real enclosing owner for nested-type lookup in return types (`REQ-2424`)                                                     | vavr `API.For2List`                                                                          |
| 6   | Explicit type-witness bypass (JLS §15.12.2.1) (`REQ-2416`)                                                                   | `Either.<String, Integer>right(1)`                                                           |
| 7   | Expected-return-type binding, excluding `BuilderReceiver` postponed targets                                                  | vavr `flatMap`/`foldLeft`                                                                    |
| 8   | Declaring-file import scope for parameter and return type refs (`REQ-2423`)                                                  | jackson, 7 to 5                                                                              |
| 9   | Kotlin PCLA: builder-receiver variable and `K10003`–`K10005`                                                                 | Kotlin gold suite                                                                            |
| 10  | Postponed variables generalized to a callback's return position                                                              | `HashMap.map` shape                                                                          |
| 11  | Kotlin postponed-atom completion with partial joint solutions (Java uses the check phase in `java_invocation_completion.rs`) | `NoInformationForTypeParameter_postponed-call-atoms-are.kt`; vavr `assertAreEqual`, 73 to 61 |
| 12  | `Error`/postponed arguments contribute no bounds (`REQ-2417`)                                                                | vavr `1d, 2d` vararg set                                                                     |
| 13  | Lambda body shape narrows SAM overloads (void vs. value compatibility)                                                       | vavr 77 to 73                                                                                |
| 14  | Arity-first search: own member must not shadow inherited overload                                                            | `ConcurrentMap.remove`                                                                       |
| 15  | Declared bound resolves an otherwise-unconstrained parameter                                                                 | jackson `rebuild`                                                                            |
| 16  | Nullability-only differences never drive a Java mismatch (`REQ-2418`)                                                        | vavr 135 to 108                                                                              |
| 17  | Invariant-position recursion in type-argument compatibility (`REQ-2421`)                                                     | vavr 25 to 7                                                                                 |
| 18  | Array `clone` returns the array type (JLS §10.7) (`REQ-2419`)                                                                | jackson `TypeBindings`                                                                       |
| 19  | Null type applies to reference parameters only, never a primitive (JLS §4.1)                                                 | jackson `assertEquals(null, anInteger)`                                                      |
| 20  | Capture at the receiver before the supertype walk (JLS §4.10.2)                                                              | jackson `EnumSet<?>.iterator`                                                                |
| 21  | Java enum's implicit `extends Enum<E>` is parameterized by itself (JLS §8.9) (`REQ-2420`)                                    | checkstyle `Scope.isIn`                                                                      |
| 22  | Nested generic call typed jointly against enclosing target variable (JLS §18.5.2)                                            | jackson `OptionalTest.roundtrip(Optional.of("test"), ...)`, `J10002`                         |
| 23  | Argument whose declared type directly extends the bound satisfies it                                                         | jackson `CreatorCollector._fixAccess(newOne)`, `J10003`                                      |
| 24  | Unannotated Java array type has platform nullability                                                                         | junit-framework `assertArrayEquals(null, ...)` x74                                           |
| 25  | Only assignment and invocation contexts give a call a target type (JLS §15.12, §18.5.2.1)                                    | jackson `CreatorCollector._fixAccess`, `(Map<?, ?>) readValue(...)`                          |
| 26  | Method's own type parameters keep declared bounds inside its body (`REQ-2425`)                                               | jackson `PropertyWriter.getAnnotation(acls)`                                                 |
| 27  | Wildcard-typed argument is captured before binding a parameter's variable (JLS §5.1.10)                                      | jackson `ClassUtil.createInstance(Class<? extends ObjectIdResolver>)`                        |
| 28  | Nested generic call is typed against the applicable overload, not the first candidate (JLS §18.5.2)                          | jackson `assertLengthValue(mapper.readValue(json, short[].class), (short) 1)`                |
| 29  | Row 6 applies to bytecode methods; explicit witnesses resolve in written scope (JLS §6.5.5.1)                                | byte-buddy `ElementMatchers.<FieldDescription>none`; vavr `TreeMap.<K, V> empty`             |

Rows 15, 16, and 17 are structural consequences of the constraint model;
if any requires a local guard, that guard is a model defect rather than
a fix (`REQ-2474`). Rows 19, 20, 24, 25, 26, and 27 are specified in
`SPC-0580`.

### Key implementation mechanisms

- **Single-entry-point solving
  (`crates/infer/vlie-inference-type-attribution/src/lib.rs`)**:
  `walk/solve.rs` is the sole entry point to constraint inference for
  call sites, with no side-by-side shadow matcher or structural fallback
  path. Inventory rows 25–28 reflect call-site input modeling handled
  directly in the constraint engine and body walker, and edge cases such
  as contradicting target types (`Retry::WithoutTarget`,
  `Solution::target_irreducible` vs. `Solution::target_contradicted`,
  `REQ-2464`) are resolved inside `walk/solve.rs`.
- **Row 26 — location-keyed method type-parameter owners
  (`crates/base/vlie-salsa/src/core_types.rs`,
  `crates/infer/vlie-type-hierarchy/src/declared_bounds.rs`)**: Method,
  constructor, function, and generic property type parameters use
  `DeclOrigin::MethodTypeParams`,
  `DeclOrigin::BytecodeMethodTypeParams`, and
  `DeclOrigin::InnerMethodTypeParams`, all deriving structural
  `PartialEq, Eq, Hash` to preserve Salsa backdating (`REQ-2475`). Owner
  factories (`vlie_def::method_type_param_owner`,
  `vlie_def::method_type_param_owner_in_view`,
  `vlie_hir_queries::method_type_param_owner`,
  `vlie_hir_queries::method_type_param_owner_in_view`,
  `walk::resolve::own_type_param_owner`, and
  `walk::resolve::declaring_method_type_param_owner`) validate member
  slots and kinds (`Method`, `Constructor`, or `Property`) against the
  underlying declaration, derive the canonical declaration name (mapping
  Kotlin `@JvmName` methods and generic property accessors in JVM view
  back to their canonical Kotlin declaration name), return
  `Option<TypeId>`, and never mint a `DeclOrigin::Error` owner; missing,
  out-of-range, or field slots stay on ordinary unresolved recovery.
  Because Salsa interns `TypeId` on `(origin, fqn)`, location-keyed
  origins keep unrelated same-named declarations (such as `get<T>` and
  `get<U>`) distinct and allow `type_decl` to answer their bounds;
  flattening `(file, top_level, nesting, member_index)` into
  `DeclOrigin::MethodTypeParams` avoids a `vlie-salsa` to
  `vlie-hir-queries` dependency, mirroring `Anonymous` and `Local`.
  `MethodTypeParamsDecl` and `BytecodeMethodTypeParamsDecl` serve
  `vlie_def::type_decl` (with `TypeDecl` equality comparing `type_index`
  and the declaration kind structurally, so a bound edit changes the
  value and invalidates its readers), whereas
  `DeclOrigin::InnerMethodTypeParams` (covering Java local/anonymous
  classes and Kotlin local classes/object expressions) is answered in
  `vlie-inference-bodies/src/declared_bounds.rs` via
  `vlie_hir_queries::inner_method_type_params` because
  `vlie_def::type_decl` cannot reach body-local declarations.
  `resolve_signature_type_ref` preserves `own > class_scope > enclosing`
  precedence, and body resolution (`resolve_type_ref_in_body_scope` and
  `collect_rigid_type_param_owners`) covers inner methods, constructors,
  and generic properties/accessors through the full enclosing chain.
  Unit tests in
  `tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs`,
  `tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs`,
  and
  `tests/crates/vlie-inference-tests/tests/it/kotlin_policy_boundary.rs`
  verify `PropertyWriter`'s `getAnnotation(acls)` body-bound check
  (`REQ-2425`), self-recursive bounded calls (`REQ-2442`), inner-class
  shadowing, local-class primary-constructor property slot alignment,
  `@JvmName` and generic property canonicalization across Java and
  Kotlin, local generic constructors and nested objects in generic
  extension getters, generic/overloaded `get` bracket-vs-direct-call
  parity with separate same-index receiver/method parameters and
  cross-file bounds (`REQ-2441`, `REQ-8553`), and
  invalid-slot/missing-declaration recovery. Gold fixtures
  `MethodTypeParamOwnerAndBounds.java`,
  `KotlinJvmNameAndGenericPropertyBounds.java`,
  `InferredTypeViolatesBounds_object-expression-generic-method-bound.kt`,
  and `InapplicableCandidate_generic_overloaded_index_get.kt` provide
  compiler-backed coverage. The `incremental_property` cases in
  `crates/analysis/vlie-analysis-declarations-java/src/generics.rs`
  check this identity against Salsa backdating for a method shifted by a
  sibling insert or removal, a method renamed in place, a method whose
  `(member_index, name)` slot a same-named overload takes over, a bound
  edited in place within one file and across files, a method of a Java
  local or anonymous class, a generic method of a Kotlin object
  expression shifted or re-bounded, a Kotlin expression-bodied generic
  function, and a `TestDb::with_logs` dependent-query execution-count
  check proving backdating under body-only and unrelated-class edits
  (`REQ-2475`).
- **Rows 20 and 27 — capture conversion (`walk/resolve.rs`,
  `vlie-type-model`)**: Implemented with `TypeKind::Captured`
  (`SPC-0500`, `SPC-0580`) and `capture_java_type`.
- **`throws` inference**: `InferVar::throws`, `Problem::exceptions`, the
  `THROWS` resolution step, and `walk/checked.rs` handle exception-bound
  variables (`SPC-0570`).
- **Supertype memoization** in
  `crates/infer/vlie-type-hierarchy/src/supertypes/mod.rs` uses one
  class view for the whole walk. `parameterized_supertypes` keeps the
  caller's view if `view_matters` holds for the applied class or any
  applied component of an intersection. Otherwise it pools the view.
  When `ty.has_transient_capture(db)` is true, `closure_in_view` calls
  the untracked `compute_supertypes` directly to keep invocation-local
  captures out of the memo. Other closures use the tracked query
  `supertypes_in_view(db, ty, view)`. The test
  `editing_a_supertype_invalidates_the_memo` checks invalidation after
  edits.

### Verification protocol

1. **Fail-before/pass-after test**: Every inference change adds a
   focused test at the owning layer that fails before the fix and passes
   after (`REQ-2470`); any test that passes with the fix disabled is
   removed (`REQ-2471`).
2. **Corpus delta and determinism**: Record per-code, per-project corpus
   deltas for inference changes, confirming determinism across three
   runs (`REQ-2472`).
3. **Performance gate**: Measure `VLIE_TIMINGS=1` before and after on at
   least `hikaricp` (small) and `elasticsearch` (large) (`REQ-2473`). A
   regression exceeding 10% on `elasticsearch` under `VLIE_TIMINGS=1`
   requires redesigning incorporation.
4. **Single-entry-point discipline**: Every call site solves through
   `crates/infer/vlie-inference-type-attribution/src/lib.rs` with no
   parallel structural fallback or shadow matcher; this design holds
   unless a confirmed deterministic corpus pass reveals a regression on
   a stable project (such as `vavr` or `rxjava`) that cannot be
   expressed inside the constraint engine, or an edge case such as
   contradicted-target re-solving proves unfixable inside
   `walk/solve.rs`.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
