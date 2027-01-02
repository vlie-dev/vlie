---
id: SPC-0560
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2250,
    REQ-2251,
    REQ-2252,
    REQ-2253,
    REQ-2254,
    REQ-2255,
    REQ-2256,
    REQ-2257,
    REQ-2258,
    REQ-2259,
    REQ-2260,
    REQ-2261,
    REQ-2262,
    REQ-2263,
    REQ-2264,
    REQ-2265,
    REQ-2266,
    REQ-6456,
    REQ-6457,
    REQ-6458,
    REQ-6887,
    REQ-7922,
    REQ-8383,
    REQ-8458,
    REQ-8466,
    REQ-8467,
    REQ-8470,
    REQ-8484,
    REQ-8525,
    REQ-8528,
    REQ-9302,
    REQ-9311,
    REQ-6961,
  ]
---

# Kotlin inference features and smart casts

## Status

| Property                  | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state      | **Partially implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| Owning crates and modules | `vlie-inference-bodies` (`entry.rs`, `call_entry.rs`, `worklist_walk.rs`, `expr/eval.rs`, `expr/post.rs`); `vlie-inference-context` (`context/`, `pcla.rs`, `refinements/mod.rs`, `refinements/facts.rs`, `refinements/join.rs`, `refinements/writes.rs`, `refinements/writes/scan.rs`); `vlie-inference-flow-attribution` (`refinements_conditions.rs`, `refinements_facts.rs`, `smart_cast_application.rs`, `smart_cast_invalidation.rs`, `loop_control_facts.rs`, `when_facts.rs`, `contract_returns.rs`); `vlie-inference-receiver-lookup` (`receiver_scope.rs`, `lexical_receiver_tower.rs`, `nullable_inference.rs`, `assignment_plugin_configuration.rs`, `callback_signatures.rs`, `delegate_operator_contracts.rs`); `vlie-inference-call-completion` (`invocation_and_lambda_attribution.rs`, `kotlin_call_postponed.rs`, `kotlin_receiver_completion.rs`, `implicit_parameter_candidates.rs`, `call_result_completion.rs`, `function_value_dispatch.rs`); `vlie-inference-expressions` (`lambda_and_constructor_scheduling.rs`, `assignment_plugin_attribution.rs`, `delegate_contract_attribution.rs`, `statement_attribution.rs`, `operator_attribution.rs`, `property_call_dispatch.rs`); `vlie-inference-type-attribution` (`functional_targets.rs`, `invocation_types.rs`); `vlie-inference-dataframe-kotlin` (`lib.rs`, `schema_properties.rs`); `vlie-inference-contract-attribution-kotlin` (`contracts.rs`, `narrow_places.rs`); `vlie-inference-nullability-kotlin` (`lambda_returns.rs`); `vlie-inference-diagnostics` (`dsl_scope.rs`, `implicit_calls.rs`); `vlie-declaration-index` and `vlie-hir-queries` (`contracts.rs`); `vlie-inference-constraints-kotlin` (constraint policy); `vlie-inference-flow-facts` (flow graph, joins, and writes); `vlie-inference-branch-coverage` (match exhaustiveness); `vlie-inference-expression-disambiguation` (references and candidate discovery); `vlie-inference-call-selection` (call selection and diagnostics); `vlie-inference-functional` (functional targets); `vlie-inference-member-attribution` (member resolution) |

Core Kotlin expression inference, `KotlinPolicy`, SAM conversion,
context-driven and single-call source builder inference, bytecode
suspend function types, trailing-lambda alignment,
delegated-property/convention checks, and forward-walk smart casts are
implemented.

## Scope

This specification owns the Kotlin-specific parts of body type inference
(extension-function calls, SAM conversion, builder inference, lambda
typing cases, scope functions, operator conventions, callable
references, index reads, Kotlin contract narrowing, suspend functions
and bytecode suspend lambdas, platform-type coercions,
delegated-property and loop/destructuring operator conventions) and the
inference flow graph (`RefinementGraph` with the `InferenceFlow`
transfer policy) shared by Java and Kotlin. It is a child of `SPC-0540`
and delegates constraint-engine mechanics to `SPC-0570` and `SPC-0580`.

## Boundary

- Declared class and extension implicit receivers, DSL markers, and
  coroutine receivers are resolved in `vlie-name-resolution`; body
  inference consumes those resolved receiver types. A lambda's implicit
  receiver cannot be bound during HIR lowering (`Expr::Lambda` in
  `crates/frontend/vlie-hir-model/src/expr.rs` holds only the receiver
  type an anonymous or local function writes) because the expected
  function type is unknown until the enclosing call's signature is
  inferred. Instead, `vlie-inference-bodies` populates
  `InferenceContext::lambda_receiver_scopes: FxHashMap<ScopeIdx, LambdaReceiver>`,
  keyed by the lambda's own scope, and `InferenceContext::implicit_its`
  once per lambda inside `bind_lambda_implicit_scope`
  (`vlie-inference-callback-attribution`,
  `method_reference_attribution.rs`), invoked by `schedule_lambda` for
  inline lambdas (Cases A and B) and by `infer_lambda_deferred` for
  Phase 2 deferred lambdas (Case C) before walking the lambda body.
- Call signature resolution must run before lambda argument scheduling
  so the expected `T. -> R` receiver is on `expected_stack` when
  `schedule_lambda` runs. `InferenceContext::fixup` keeps the solved
  receiver types and effective labels of `lambda_receiver_scopes` as
  `InferenceExtras::lambda_receivers` (`LambdaReceiverEntry`), which the
  members of a local or anonymous class read in O(1) per enclosing
  lambda scope, since they have those receivers and labels too, and
  which name completion reads (`SPC-0300`). A receiver that still holds
  an inference variable is left out.
- Compiled Kotlin metadata (JVM bytecode and metadata fragments)
  supplies callback parameters' declared extension receivers separately
  from their ordinary parameter types and suspend status (`SPC-0730`).
  After argument mapping and type substitution, the selected library
  signature supplies these inputs to the lambda scope binder. This
  applies to top-level generic factories with omitted defaults,
  companion-object builders, inherited members, and overloaded extension
  calls. Nested receiver lambdas retain their own receiver types and the
  effective labels of their enclosing receiver scopes.
- The DSL-marker restriction covers every implicit receiver at a use,
  those of function literals included (`REQ-2525`). `check_dsl_scopes`
  (`vlie-inference-diagnostics`, `dsl_scope.rs`) runs after the walk
  over each bare name and call, and over each call of a member extension
  on a written receiver: it finds the implicit receivers the selected
  member or extension is reached through, with the dispatch receiver
  that selection chose for a member extension of a generic class
  (`Candidate::dispatch`), and reports `K06004` when a nearer receiver
  shares one of its markers (`vlie_resolve::dsl_markers_of`). The walk
  selects the declaration first and the restriction then rejects it, as
  kotlinc does, so a declaration further out doesn't answer in its
  place, and the use keeps its type. Constructors, enum entries and
  static members need no receiver and are never hidden. Markers come
  from the receiver's class and its supertypes; a marker annotation
  written on a function type or on a receiver type is not read.
- Smart casts run on the graph of persistent value facts built during
  the forward expression walk in `vlie-inference-bodies`. Inference has
  no dependency on the diagnostic graph of `vlie-cfg-queries`
  (`REQ-7900`).
- Kotlin generic call solving runs through `KotlinPolicy`
  (`crates/infer/vlie-inference-constraints-kotlin/src/lib.rs`) on the
  shared constraint engine, keeping nullability significant and omitting
  Java boxing/unboxing rewrites.

## Behaviour

Kotlin bytecode members expose default arguments, extension receivers,
parameter types and property relationships through the declaration
adapter. A definitely non-null type retains its underlying type for
resolution. JVM mapped-type equivalence depends on the active
compilation platform.

For Kotlin library calls, the extension receiver constrains the method's
type parameters independently of the value arguments. The receiver takes
no value-parameter slot. A source extension, top-level or a member one,
reads its receiver type in its declaring file's scope, and a class
file's takes it from the class file's metadata. The candidate carries it
(`Candidate::extended`), with a member extension's class type parameters
replaced by its dispatch receiver's arguments (`SPC-0550`), and
`extension_constraint` in candidate preparation relates it to the actual
receiver. Scope-resolved calls use parameter shapes from source
declarations or Kotlin metadata to pass the supplied arguments and their
mapped formal types to the Kotlin overload selection and call inference
(SPC-0550). Positional vararg elements and spreads are checked against
the element type. A named vararg argument without a spread is checked
against the corresponding Kotlin array type, such as `CharArray` for
`vararg delimiters: Char` or `Array<out String>` for
`vararg delimiters: String`. For a star or default import, inference
compares receiver classifiers with the actual type and its supertypes in
import order. A bound property reference has no parameters. An unbound
property reference takes the qualifier type as its parameter. Both
return the property's type with receiver arguments substituted.

### Kotlin inference features

- **Expected result types**: The declared return type of a Kotlin
  function constrains generic calls in its expression body and in values
  returned to it (`SPC-0540`). For example,
  `fun names(): List<String> = listOf()` infers `String` for the element
  type even though the call has no arguments. Kotlin non-indexed
  assignments (`Expr::Assign`) type the target before the value so the
  assigned property or local type supplies the value's expected type.
  Kotlin Elvis (`Expr::Elvis`) propagates `Expected::Type(T?)` into its
  left-hand operand when the outer expected type is resolved `T`.
  Interface delegation specifiers (`object : I by delegate()`) lower
  with the delegated interface as the expected type. Delegated
  properties with a written type (`val x: D by expr`) supply an upper
  bound on the selected getter result when it mentions a generic
  delegate factory's return-class parameters. This constraint is
  prepared in `delegate_contract_attribution.rs`
  (`vlie-inference-expressions`). If the factory returns a provider,
  `provideDelegate` determines the receiver for `getValue`. Before the
  receiver expression is attributed, the delegate factory probe resolves
  a simple path in lexical scope. A local or captured value supplies its
  available type. A member or top-level property that shadows a
  classifier is typed through normal expression attribution. If the
  probe supplies no receiver type, preparation retains the written
  property type. The call's receiver continuation resolves the getter
  constraint before it chooses argument targets. Kotlin branching
  arguments (`if`, `when`, `try`, `?:`, and block tails) propagate
  argument and lambda-result positions via `add_poly_operands` and join
  their leaf expressions into the enclosing call's constraint system
  through `JoinedKind::Branches`.
- **Implicit property types (property attribution)**: A source property
  whose header omits its type takes the type of its initializer or the
  result of its delegate's `getValue`. A getter-only property takes its
  getter's written return type or, when the getter omits it, its
  expression body's type. Bare and qualified reads of named class
  members and file facade properties use the same inferred type. Member
  reads substitute the receiver's type arguments. The property body
  participates in the same cycle-safe type inference as an
  expression-bodied function (SPC-0540).
- **Extension functions (candidate preparation and call completion)**:
  Candidates come from `file_import_map` and enclosing scopes, with
  receiver type compatibility checked against the call's receiver
  expression (`REQ-2266`). A source member that takes no receiver
  doesn't hide an extension farther out: in
  `class C { fun f(b: B) = b.f() }`, where `B` has no member `f`, the
  call reaches a top-level `fun B.f()` through
  `resolve_extension_in_body`.
- **SAM conversion (callback attribution, functional descriptor
  attribution)**: When a lambda or method reference targets a functional
  interface (`target_descriptor` / `extract_sam_signature`), the lambda
  is typed as the interface type, not as `TypeKind::Function`
  (`REQ-7922`). Case B infers the body against the SAM parameter types.
  A Kotlin Case A lambda whose expected type is a functional interface
  (`kotlin_sam_target`) binds its written parameter types and records
  the interface type when the interface's method takes as many
  parameters, or one parameter for a lambda written without a parameter
  list (`KotlinSites::is_parameterless_lambda`), which takes it as `it`:
  `{ }` passed for a Java `Runnable` is a `Runnable`, and
  `{ it.isEmpty() }` or `{ true }` for a
  `fun interface Check { fun test(value: String): Boolean }` is a
  `Check`, whose `it` is a `String`. An anonymous `fun` and an explicit
  empty parameter list `{ -> true }` get no implicit parameter, and
  overload resolution counts `{ -> true }` as a function of no
  parameter, so it rules out a candidate that expects one
  (`literal_meets_function_type`). A lambda whose target is a Kotlin
  function-type class (`kotlin.Function1` or
  `kotlin.jvm.functions.Function1`, as a compiled member or an inherited
  type argument spells it) is a function of that type and records
  `TypeKind::Function`. The lambda of a SAM constructor
  (`Check { it.isEmpty() }`, also qualified as `Outer.Check { }` or
  `java.util.function.Function<Box, Int> { }`) has the interface
  method's function type as its expected type
  (`sam_constructor_parameter`), at the type arguments the call writes,
  else at those of the interface type the call is expected to give.
  Kotlin identity type arguments name bare type parameters, so
  substitution of a written type argument keeps its nullability. Java
  SAM constructor parameters retain the Java signature's flexibility. In
  both cases an unsolved SAM return type argument is refined from the
  inferred body type via `refine_sam_return_type_arg`. A contextual JDK
  SAM constructor whose lambda reports a return nullability violation
  retains the contextual interface type, so the same violation does not
  also become an initializer mismatch. A lambda passed to a generic
  class constructor takes its SAM target from the constructor's
  partially instantiated candidate, including class type arguments fixed
  by the expected constructed type or other call arguments (SPC-0550).
  `target_descriptor` applies the target declaration's Kotlin
  fun-interface or Java SAM eligibility rule (SPC-0550): a Kotlin lambda
  converts to a Kotlin `fun interface`, to a Java single-abstract-method
  interface (`Runnable`, `Comparator`, for a compiler before 2.5.0 also
  a `sealed` one, SPC-0180), and through Kotlin's function-type classes
  (`kotlin.jvm.functions.Function1` in a Java signature), and to no
  Kotlin interface declared without `fun` (`REQ-2058`), whether declared
  in source or read from a class file (`kotlin.Comparable`,
  `kotlin.collections.Iterable`), and to no complete Java interface with
  zero or multiple abstract methods (`java.io.Serializable`,
  `CharSequence`). Against such an interface, a Kotlin lambda with no
  parameters or with every parameter type written stays in Case A and
  records `TypeKind::Function`, its result type taken from its body. An
  implicitly typed one, `{ value -> value.length }`, takes Case C: the
  initializer check reports `K08001` at the lambda and leaves the
  lambda's variable unbound (`deferred_lambda_meets_no_interface`), so
  `K10006` reports the parameter, as kotlinc reports both. A Java lambda
  keeps Java's rule and converts to a Kotlin interface declared without
  `fun`. The Kotlin initializer check (`K08001`, `SPC-1590`) uses the
  same rule, so `val p: Plain = { }` and `val p: Plain = task::act` for
  a Kotlin `interface Plain` are type mismatches. A call overload whose
  parameter at a lambda argument is such an interface is not potentially
  applicable (callback attribution's `potentially_applicable`, overload
  applicability's `is_never_functional`, `SPC-0550`). When the
  compilation's Kotlin options configure the plugin
  `org.jetbrains.kotlin.samWithReceiver` with `annotation=<fqn>`
  (`KotlincOptions::sam_with_receiver_annotations`), which has no
  presets, functional descriptor attribution moves the first parameter
  of an annotated functional interface (or one inheriting from an
  annotated interface) into `FunctionType::receiver` so SAM lambdas bind
  that argument as their implicit receiver. The configured annotation is
  read from the interface's source or class file, including the JVM's
  runtime-visible and runtime-invisible class annotations. A Kotlin fun
  interface whose abstract method is an extension supplies its declared
  receiver and suspend shape through `FunctionType`, with the
  interface's generic type arguments substituted in both the receiver
  and its value parameters. The same descriptor supplies direct SAM
  conversion, the function type of a SAM constructor, and common
  callback input selection across overloads. Java readers keep the JVM
  parameter representation of an extension or suspension. Kotlin
  `FunctionN` / `KFunctionN` applied values also participate in SAM
  conversion and arity matching
  (`subtype_checker::function_value_signature`, overload applicability's
  `lift_function_arg`). A value whose nominal class or interface
  implements a Kotlin function class supplies the substituted inherited
  function signature in the same conversion. Applicability compares that
  signature with the target SAM descriptor, allowing the
  plain-to-suspend conversion on the argument and checking its actual
  parameters and result. A SAM interface without a function-class
  supertype is not itself a function value. `extract_function_type`
  expands function type aliases. In Kotlin views, supertype type
  arguments canonicalize JVM mapped primitives and boxes
  (`java.lang.Integer` to `kotlin.Int`) via `canonicalize_type_in_view`.
- **Builder inference / PCLA (callback attribution and call
  completion)**:
- Builder inference represents postponed builder receiver variables
  directly in the type system (`TypeKind::InferVar` with
  `InferVarFlavour::BuilderReceiver`, `REQ-9311`). The inference context
  stores pending body constraints in `vlie-inference-context`'s
  `pcla::Pcla`, whose base is an `InferenceSession` keyed by those
  identities. A lambda literal's `vlie_hir_queries::Expr::Lambda`
  carries no receiver because the expected function type is known only
  during inference after HIR lowering.
- `generic_param_types` runs `partial_instantiation` for the candidate's
  remaining postponed atoms. It joins open generic argument calls and
  uses the receiver, expected result, attributed arguments, and recorded
  builder bounds to determine the next atom's input types (`REQ-8467`),
  keeping a builder type parameter open as `BuilderReceiver` across all
  builder lambdas of the same call (`pending_builder_for`) so several
  builder lambdas contribute lower bounds jointly. Completion attributes
  one ready atom at a time, preferring known inputs in source order and
  recovering in source order if none are ready. A lambda result can
  inform a later lambda's input or a nested invocation's type argument.
  The selected candidate completes the joined system (`SPC-0550`).
  Speculative nested-call attribution uses `try_call_attribution` in
  `vlie-inference-call-snapshots` (`call_snapshot.rs`). The operation
  retains accepted constraints, flow facts and implicit-return
  dependencies while discarding trial diagnostics. A rejected attempt
  restores the saved call-subtree state. Call completion owns the
  suspension eligibility and continuation.
- A remaining type parameter occurring in a lambda's receiver, in a
  compound value parameter of a function or SAM callback, or in a
  callback's return position is minted as
  `TypeKind::InferVar { id, flavour: InferVarFlavour::BuilderReceiver }`
  rather than `Error` (`REQ-9311`).
- Inside the lambda body, every selected call passes through
  `record_builder_bounds` in expression disambiguation, a generic or a
  plain one, on a written or an implicit receiver. Selected
  constructors, constructor delegations, and function-value calls
  collect these bounds too. Explicit type witnesses substitute the
  callee's parameters before bound collection. Receiver-function values
  and local extensions retain the actual receiver and declared receiver
  slot in the selected candidate, including when the receiver comes from
  the implicit tower. A parameter or extension receiver type that
  carries a `BuilderReceiver` variable takes a bound from the argument
  or receiver (`extract_postponed_bindings`). Conversely, an open actual
  type is constrained by the expected type
  (`extract_postponed_from_expected`). Both reductions belong to
  `vlie-inference-receiver-constraints::receiver_call_constraints`. An
  invariant type argument contributes equality. An occurrence in a
  covariant position retains the bound direction, and a contravariant
  position reverses it. Function receiver and value parameter types are
  contravariant, and result types are covariant. A typed callable
  reference therefore constrains its open function signature. When a
  delegate initializer is a call or property/local access carrying an
  open variable, its selected `provideDelegate`, `getValue`, and
  `setValue` conventions contribute their argument bounds and the
  declared property's getter result constraint to the same system. An
  expression such as `this` has no delegate candidate, so the declared
  getter type must fit through the variable's existing declaration
  bounds. Inferred extension type arguments contribute lower bounds in
  place of equalities unless the call writes them. Untyped integer
  arguments contribute an `IntegerLiteral` type, which survives
  incorporation and supports each fitting integer type.
  `put(1); sorted()` leaves the builder open to `sendLong()`. A variable
  that is equal to a type is that type for the rest of the lambda, whose
  receivers take it (`record_postponed_bindings`), so
  `drain { sendText(); sendInt() }` calls `sendInt` on a `Sink<String>`
  and reports `K06011` there. An extension whose declared receiver
  contradicts the bounds so far doesn't take the builder either
  (`builder_receiver_fits`), which incorporates the receiver bounds in
  the connected body constraint component. A solve that doesn't import
  the body constraints, such as the check of an extension's receiver,
  still checks the structure around an enclosing builder call's
  variables: it reads each such variable as an error type, so a
  `Sink<α>` is no `Holder<T>`, bounded or not, and a `() -> α` is no
  `Class<T>`, while a bare `α` bounds nothing (`solve_with`). So
  `Class<T>.kotlin` is no candidate on either receiver, and the name
  `kotlin` stays a package qualifier there.
  `record_lambda_return_postponed_bindings` uses the same extraction for
  callback results. A nullable variable occurrence `α?` contributes the
  non-null part of the actual type as the bound for `α` (`SPC-0570`,
  REQ-2412). A bare occurrence retains actual nullability. Body bounds
  enter the common inference-session storage with their expression
  identities; the arguments enter `ctx.postponed_consumed_args` for the
  no-information check.
- In an expected-type context, `record_postponed_from_expected` extracts
  upper bounds from open actual types and lower bounds from open
  expected types. An expression carrying a `BuilderReceiver` variable
  may meet a concrete non-top expected type in generic or non-generic
  call arguments, typed locals, assignments, destructuring components,
  or delegate constructors, marking those constraint-bearing expressions
  in `ctx.postponed_consumed_args` and deferring assignability checks
  into `ctx.postponed_assignability`. Each check retains its owning
  assignment or selected call, so reverse expected-type mismatches
  report at the inner use (`K08001`, `K12001`, or `K11003`).
  `record_builder_bounds` records the same way what a plain parameter
  says about a value argument that carries a variable. The bounds of
  both directions enter the body constraint storage.
  `resolve_generic_method` imports them through `Problem.recorded`
  (`REQ-8466`), mapping stable identities to candidate variables and
  importing the connected component of open variables from other calls.
  A generic PCLA call contributes its trial's reduced direct constraints
  when selected. The enclosing completion registers every variable owned
  by committed body calls, including independent components. Proper
  independent solutions can be used during body attribution; connected
  variables remain open. Candidates solve in their own systems. Named
  calls, properties, callable references, operators, indexed writes,
  compound assignment, containment and iteration semi-fix an exposed
  builder variable from its connected component when a proper type
  resolves it. The fixed substitution is available to later expression
  reads, including reads of compound lambda value parameters, so later
  calls check against the fixed type. A selected explicit receiver that
  remains unfixed reports `K10008` (`SPC-1610`). Completion retries
  without contradictory body upper bounds, retains declared bounds, and
  replays deferred assignability checks with the completed
  substitutions. Missing information in a committed call is reported
  when the containing body is published.
- Both source and complete class-path builders (`buildList`, `buildMap`,
  `sequence`) run the same K2 builder inference and diagnostics
  (`K10003`–`K10005`); `resolve_generic_method` skips those diagnostics
  for erased or incomplete class-file signatures, annotated callbacks
  whose attribution remains provisional, and already-reported or
  ill-formed calls. Calls inside a builder lambda enter
  `KotlinCallMode::PclaPostponedCall` only when their arguments or
  target carry an enclosing call's postponed variable
  (`type_contains_outer_postponed`).
- `InferenceContext::fixup` takes completed invocation substitutions,
  including every informed variable of a committed body call decided by
  the outer candidate. It runs `substitute_solved_infer_vars`
  unconditionally throughout compound types, including definitely
  non-null intersections, so any unsolved `BuilderReceiver` variable
  becomes `TypeKind::Error` and never escapes into `InferenceResult`
  (`REQ-8467`, `REQ-2401`). When a solved Kotlin type argument is
  `T & Any` for a type parameter whose upper bounds admit `null`,
  `T & Any` was not explicitly supplied by the arguments, and the call's
  result type uses that parameter in an invariant or contravariant
  position (receiver lookup's `widen_to_type_variables`), the result
  widens `T & Any` back to `T` across compound types (including
  enclosing `outer` types, intersections, and flexible types) using
  bounded iterative traversal (`MAX_TYPE_VISIT_NODES = 512`, returning
  the conservative choice when the cap is reached).
- Context parameter patterns are lexical bindings separate from the
  positional parameters. Body and local function entry resolves their
  declared types before inferring defaults and body expressions. Named
  context values supply their types to ordinary receiver selection and
  overload resolution. An anonymous function value's structural function
  type includes its context parameter types in declaration order before
  its ordinary parameter types. Expected callback inputs use the same
  order, so only the ordinary parameter suffix supplies types for its
  positional patterns. A named local function retains its positional
  declaration signature for call argument mapping (`REQ-6102`). An
  anonymous function's receiver is the receiver it writes. An ordinary
  anonymous function can take a contextual extension receiver as its
  first positional parameter when the arity matches, retaining an
  ordinary function type. A direct lambda argument inherits the
  contextual receiver. A lambda producing an ordinary function value can
  instead write the receiver as its first positional parameter when the
  total input count matches. This also applies to a branch result under
  a receiver function target, including branching call arguments. Inline
  and deferred attribution use the same input adaptation.
- **Lambda inference cases (callback attribution, body entry)**:
- **Case A**: Every parameter type is explicit in source (including
  zero-parameter lambdas and lambdas written without a parameter list);
  the body is inferred immediately. A lambda without a parameter list
  whose expected type is a function type of one parameter records the
  function type with that parameter, whether or not its body reads `it`.
  The lambda records the interface type when it is a Kotlin lambda whose
  expected type is a functional interface of its arity, or of one
  parameter for a lambda written without a parameter list. Otherwise it
  records `TypeKind::Function`, whose result is a written return type or
  else the body's type (`kotlin_literal_result` for a numeric literal
  result: the expected function type's result when the literal fits it,
  `Long` for `{ 1 }` passed as a `() -> Long`, and else the Kotlin class
  of the literal's own type, `Int` for `{ other: Int -> 0 }`). A Kotlin
  lambda literal is `suspend` when its expected function type is, so
  `val s: suspend () -> Int = { 1 }` is clean; an anonymous `fun` never
  is.
- **Case B**: Parameter types come from an expected `TypeKind::Function`
  or SAM interface (`REQ-2260`), including the common input types of
  competing member and extension overloads (`SPC-0550`). Lambdas with
  mixed explicit and implicit parameters honor each explicit parameter
  annotation in both Case B scheduling and `joint_argument` while
  inferring the remaining parameters from the expected callable type. A
  competing overload whose parameter has a known non-functional
  descriptor does not veto the functional target of a Kotlin lambda. A
  shared callback input target binds the parameters and infers the body
  without an expected result type, in both Cases A and B. Type arguments
  written at the call (`transform<Int> { x -> .. }`) take the place of
  the callee's type parameters in that type before the lambda is typed,
  with no inference (`explicit_witnesses`, `REQ-6955`). An anonymous
  function whose written input list includes the expected extension
  receiver receives the equivalent ordinary function shape. Lambda
  literals take the receiver from the contextual function type, so an
  extra written value parameter makes their shape inapplicable. A
  non-null `Unit` bound on a callback output supplies its Unit context
  before the callback body is attributed, including through nested
  calls. A declared Unit expression body also supplies that context. A
  bare local return gives the lambda a Unit result and completes a
  generic normal tail against Unit before discarding its value.
- **Case C**: No expected function or SAM type is available; parameters
  get fresh inference variables and the body is deferred to Phase 2 (up
  to two passes via `infer_lambda_deferred`, `REQ-2261`). When Phase 2
  unifies a Kotlin deferred lambda with a concrete `TypeKind::Function`
  or `FunctionN` target of matching arity (or a Java deferred lambda
  with a SAM target), `infer_lambda_deferred` calls
  `bind_lambda_implicit_scope` with the resolved (or written) receiver
  and parameter types before walking the body and preserves `receiver`
  and `suspend` on the recorded function type. Kotlin branch and elvis
  unification against a SAM interface performs no SAM conversion, so its
  unconstrained parameters report `K10006`. After Phase 2, Kotlin
  reports `K10006 KCannotInferParameterType` for wholly unconstrained
  non-synthetic lambda parameters unless the enclosing call itself
  failed to resolve or a call around it has an expected type
  (`targeted_calls`).
- **Branch types (`branch_join::of_branches`, `REQ-6961`)**: The
  branches of an `if`, a `when` or an elvis, and the results of a
  lambda, join to the wider of two types when one is a subtype of the
  other, and to their least upper bound otherwise. A branch whose own
  type is an error has its own report and takes no part, whatever the
  order of the branches: `if (b) missing else 1` is an `Int`. The
  expression has no known type when no branch has one, or when only null
  or a branch that gives no value stands beside the unknown one: kotlinc
  has a `Nothing?` there, but a type can also be unknown because it
  wasn't inferred. Two branches that are lambdas of different known
  types have the function type both share: `{ x: Int -> x }` beside
  `{ x: Int -> "a" }` takes an `Int` and gives the common supertype of
  `Int` and `String`. The expression has no type when a parameter or the
  result of one of them isn't known. A third lambda doesn't replace
  that, so all entries of a `when`, and the values inside a nested
  branch without a type, are judged together. Before two types join,
  `branch_join::complete` gives each type argument that one branch
  leaves unknown the one another branch has, in either order and at any
  depth: `if (b) emptyList() else names` is a `List<String>` for a
  `names: List<String>`, and `Pair(emptyList(), listOf("x"))` beside
  `Pair(listOf(1), emptyList())` gives a
  `Pair<List<Int>, List<String>>`. A branch of a subclass completes one
  of its supertype through the type arguments it gives that. The known
  arguments, their projections and their nullability stay. A `try`
  completes its value from its `catch` blocks in the same way. A type
  parameter that a generic call in a branch leaves open is reported only
  when the joined type doesn't have it (`branch_join::inform_calls`,
  SPC-1610). Standalone branching expressions retain incomplete leaf
  calls until the common result supplies their completion target. The
  solver publishes the leaf instantiations with their declared bounds
  and the nullability of each branch, including the nullable left
  operand of an elvis and a nullable fallback. Branches inside an
  enclosing invocation or callback continue in its joint constraint
  system. A type variable is one unknown type, so `U : Animal` and `Dog`
  join to `Animal`.
- **Implicit parameter `it` (callback attribution, type attribution,
  expression disambiguation, call completion, `REQ-8482`)**: A lambda
  written without a parameter list takes an implicit parameter `it` only
  where its target is a function type or a functional interface's method
  of one parameter besides a receiver. When `schedule_lambda` reaches
  such a lambda, implicit parameter entry decides what its target gives:
  the parameter's type (`ImplicitParam::Typed`), no parameter
  (`Absent`), or nothing that inference can tell (`Unknown`).
- **Targets that give no `it`**: The parameter is `Absent` when the
  target takes none or several parameters, when it is a type Kotlin
  makes no function of (`Any`, a plain interface, `Function<R>`, a type
  parameter with such bounds), and when there is no target at all
  (`implicit_it::gives_no_target`): the initializer of a `val` without a
  written type, an expression body without a written result, the operand
  of a cast or of `==`, or an argument whose type variable nothing else
  informs, as in `listOf({ it })` or `run { { it } }`. The parameter is
  `Unknown`, and nothing is reported, when the call around the lambda
  resolves to no function or its candidates expect different types. The
  frames of `expected_stack` keep the two apart: `Expected::Nothing` and
  `Expected::Inferred` (the result of a declaration that writes no type)
  say that nothing is expected, `Expected::Type` holds the expected
  type, and `Expected::Unknown` says that inference couldn't tell it. A
  sibling result of a function type informs a lambda in an `if`, `when`,
  `try` or elvis expression (`implicit_it::informed_frame`), and a
  `return` with such a value informs the other results of its lambda, so
  neither lambda counts as one without a target.
- **What a name `it` means**: `InferenceContext::implicit_its` holds,
  for each lambda without a parameter list, the implicit parameter that
  `it` names directly inside it: its own, or for an `Absent` one that of
  the lambda around it, which the walk types first. A name `it` and a
  call `it(..)`, `x.it(..)` or `x?.it(..)` read the entry of the
  innermost such lambda around them (`KotlinSites::implicit_it`,
  `SPC-0610`), past every lambda with a parameter list. So `it` in
  `{ y -> it }`, `{ -> it }`, `{ val task = { it } }` or a lambda passed
  for `() -> Unit` is the parameter of the lambda around it, at one
  lookup for each use however deep the lambdas nest (`REQ-8530`). The
  lambda's parameter hides an `it` declared around the lambda, and a
  local or parameter `it` declared inside the lambda hides the lambda's.
  An `it` with a known type has it, narrowed by the smart casts keyed by
  its lambda, and `it(..)` calls the value. A dotted call
  `receiver.it(..)` invokes that value when its function type takes the
  written receiver and arguments, after applicable receiver members and
  before farther extension declarations (`SPC-0550`). Dotted calls merge
  declared bindings and implicit parameters into a lexical sequence. A
  refused candidate leaves enclosing levels eligible, including when a
  closer local or parameter is written `it`; the closest
  receiver-function candidate supplies recovery. An `Unknown` one has an
  unknown type and reports nothing. An `it` that no lambda takes
  resolves as any other name, so it reports `K06004` when nothing else
  declares it (`SPC-1570`).
- **`it` in the members of a nested class**: Where a body declares a
  local or anonymous class, `implicit_it::record_at_class` records what
  `it` names there and its ordered dotted-call candidates, with the
  smart casts in force, as `InferenceExtras::class_implicit_params`. The
  body of a member reads its declaring body's owned entry
  (`ParameterlessLambda::Enclosing`, `vlie-inference-type-attribution`,
  `class_facts.rs`) through the query that also gives it the class's
  flow facts, whose cycle recovery yields `Unknown`. Captured declared
  bindings retain their defining body and binding identity. Captured
  implicit parameters retain their narrowed types in lexical order. The
  candidates follow the member's own lexical scopes. A class nested in
  such a member passes the enclosing sequence on.
- A lambda without a parameter list never takes Case C, since `kotlinc`
  gives a lambda with no expected function type no implicit parameter to
  infer. `InferenceResult::implicit_lambda_param` gives consumers the
  parameter's type for a lambda of a function type and for one converted
  to an interface.
- **Local functions and function values (`REQ-6887`)**: A local
  function's name has the type its signature declares while its body is
  typed, so a recursive call has the declared result; one with an
  expression body and no written result has no such type. A call whose
  callee is a value of a function type (`f(1)` for a local, parameter or
  property `f`) has that type's result.
- **Lambda implicit receivers (`REQ-8373`)**:
  `bind_lambda_implicit_scope` in callback attribution binds both
  `implicit_it` and `InferenceContext::lambda_receiver_scopes` once per
  lambda, shared by `schedule_lambda` (Cases A and B, including
  zero-parameter builder lambdas) and `infer_lambda_deferred` (Case C
  once unified), when the expected or unified type carries
  `Function { receiver: Some(T), .. }` or shared callback inputs with a
  receiver, or with the receiver type an anonymous or local function
  writes. `vlie-inference-receiver-lookup`, `lexical_receiver_tower.rs`
  builds the lexical tower (`lexical_receivers`) innermost first,
  interleaving each local or anonymous class before the lambdas around
  its declaration and before enclosing item-tree classes. `Expr::This`
  and `this@label` (`kotlin_this`, reading outer lambda labels in O(1)
  from `InferenceResult::lambda_receiver_with_label` via
  `capture_site`), bare calls (bare-call applicability), and property
  lookup (bare property paths via `infer_path` in
  `path_and_field_attribution.rs` and extension property lookup via
  extension property attribution and candidate preparation, applying
  `member_smartcast` and matching prepass write targets in
  `resolve_narrow_target`) consult it through
  `BodyScopes::lambda_scopes` (`SPC-0610`), so the lookup never costs
  the statements between them (`REQ-8530`). A receiver lambda can supply
  the dispatch receiver of an extension property with either an explicit
  or an implicit extension receiver. A generated DataFrame schema type
  propagates through the same generic callback substitution, so a lambda
  with an instantiated columns scope or row receiver reads the schema's
  typed column or scalar properties (`SPC-0540`). A local declaration
  that a bare call can invoke comes before every literal's receiver.
  Instance-only field and property lookup (`FieldScope::InstanceOnly`,
  used for Kotlin instance and implicit receivers) excludes enum
  constants alongside Java `static` fields, while `FieldScope::Any`
  keeps them for Java member access and Kotlin type-qualified static
  access.
- **Scope functions (callback attribution and call completion,
  `REQ-8484`)**: Value-parameter scope functions (`let`, `also`, and
  user-defined equivalents such as
  `fun <T, R> T.myLet(block: (T) -> R): R`) solve `T` from the receiver,
  and collection transforms such as `map` solve `T` from the element
  type, giving the lambda's written parameter (Case B) or its implicit
  `it` (Case A) its type at every level of nesting. Receiver-lambda
  scope functions (`with`, `run`, `apply`, `myRun`, `myApply` with
  `block: T.() -> R`) populate `lambda_receiver_scopes` through
  `bind_lambda_implicit_scope` when their postponed atom is attributed.
  In a safe call, `x?.let { }`, the receiver's type holds no null.
- **Operator conventions (operator attribution and function-value
  dispatch)**: `+`, `-`, `*`, `/`, `%`, unary `-`, `+` and `!`, `in`,
  `!in`, `a[i]` and the call `a()` of a value whose type is no function
  type are typed as the call of `plus`, `unaryMinus`, `contains`, `get`,
  `invoke` and so on that they stand for, through the resolution and
  candidate result a named call uses (`REQ-2262`). A member, an
  inherited member and an extension are found alike, with the receiver's
  type arguments substituted, and an omitted return type is read. An
  array's `a[i]` is its element. An operator that a built-in class
  declares for its operands is typed without a lookup: arithmetic
  follows the numeric promotion, a concatenation is a `String`, and the
  sign of a `Byte` or `Short` is an `Int`. An `in` or `!in` condition of
  a `when` (`Expr::WhenIn`) is the call of its operand's `contains` with
  the subject. The function is recorded at the operator expression in
  `call_resolutions`, as a named call's is; a call of a value keeps the
  value's declaration, and the `invoke` it reaches is recorded in
  `operator_resolutions` (`SPC-0540`). The value can be that of the
  property of a Java getter (`REQ-9917`): `r.callback(1)` calls what
  `getCallback()` returns, and the call is recorded as one of the
  getter. `in` and `!in` are `Boolean`. The subject of a `when`
  condition has the smart casts of the entries before it. An operator
  that selects no one function is of an unknown type. A lambda or
  callable reference that is the argument of `a[i]`, `a + b`, the other
  arithmetic operators or a compound assignment `a += b` waits for the
  receiving operand's type (`schedule_argument`,
  `PostStep::OperatorCallback`) and takes the parameter type of the
  convention's function as its expected type, as an argument of a named
  call does. For that type a compound assignment asks `plusAssign` first
  and `plus` next, including a generic invocation as its value operand.
  An indexed write attributes its receiving operand and indices before
  using the `set` parameter to type the value. This supplies the input
  types of a lambda stored through `set`, independently of `get`.
- **Operator selection (operator overload selection)**: An operator
  calls only a function declared `operator`: `select` answers `Unique`,
  `Ambiguous`, `Absent` or `Unknown`, and only `Unique` records a
  function.
  - An override inherits the modifier from the function it overrides,
    through supertypes of any language, and a Java method needs none. A
    function without the modifier is no candidate and hides none, so an
    `operator` extension answers where a member of the name isn't an
    operator.
  - The members of the receiver's type come first, and then the
    extensions of the nearest scope with one that takes the receiver and
    the arguments. A tier with several applicable functions and no most
    specific one makes the operator ambiguous, and no later tier is
    asked. Every tier is asked with the operands' declared types before
    any is asked with the types that unstable smart casts give them
    (`SPC-1680`), so an extension that takes null comes before a member
    that doesn't.
  - A function the body declares is recorded as the candidate it is, and
    settles its arguments as any other.
  - Ranges (`a..b`, `a..<b`) and reads with several indices (`a[i, j]`),
    which lowering writes as calls, are selected in the same way.
  - An operand of an unknown type, a receiver whose supertypes don't all
    resolve, an extension whose type arguments the receiver and the
    arguments disagree on, and a variable that a closure reassigns leave
    a missing function unjudged.
- **Operator reports (`vlie-inference-expressions`,
  `operator_report.rs`)**: An operator that selects no function is
  reported with the code of kotlinc's verdict: `K06004` when nothing of
  the name takes the receiver, `K06011` when one extension of another
  receiver exists, `K11003` when several operators of the name don't
  take the operands (`SPC-1570`, `SPC-1620`), `K18005` when only a
  function without the modifier takes them (`SPC-1690`), and `K06008`
  when it is ambiguous. One operator function that alone fails its
  argument is unreported, as for a named call. The range is the
  operator's token between or after operands, the whole expression for a
  prefix operator and an index expression, the brackets for a missing
  `get` or `set`, and the whole assignment for an assignment operator
  without the modifier. A nullable receiver has its own check (`K12005`,
  `SPC-1630`).
- **Operators typed apart from their function
  (`operator_call::record_function`)**: `<`, `>`, `<=` and `>=` are
  `Boolean` whatever `compareTo` returns, `++` and `--` call `inc` and
  `dec`. A prefix increment or decrement has the type of the target read
  after the write. `flow::narrow_to_assigned` establishes the candidate
  type, including a non-null narrowing, and tests the post-write read
  against the ordered capture relation. A local whose capturing writes
  preserve the candidate keeps that type, as does a read before a
  narrowing-breaking capture. An unstable local yields its declared
  type. A property retains its read type, and an indexed target yields
  the type of `get`. A postfix increment or decrement has the type of
  the operand before the write. An indexed assignment calls `set` with
  the indices and the value, which goes to the last parameter of `set`
  whatever defaults or `vararg` come before it. The function is recorded
  in `operator_resolutions` (`SPC-0540`), at the operator expression
  and, for `set`, at the indexed target.
- **Compound assignment (`vlie-inference-expressions`,
  `assign_operator.rs`)**: `a += b` calls `plusAssign` or writes back
  `a + b`. The value operator applies when its result, with the
  receiver's type arguments substituted, is assignable to `a`. When both
  apply, a target that can't be reassigned (a `val`, a parameter, a
  call's result, the property of a Java getter with no setter) takes the
  assignment operator and any other target is ambiguous (`K06008`). An
  operand of an unknown type records neither. Flow analysis reads the
  same selection, so an ambiguous assignment writes nothing there.
- **Indexed write-back**: `a[i] += v` and `a[i]++` read `get`, and `set`
  is selected with the type of the value operator's result, not with the
  type of `v` or of the element. An indexed target counts as one that
  can be reassigned when a `set` takes that result. An assignment
  operator calls no `set`.
- **Built-in operators (`operator_call::built_in_sign`)**: The operators
  of the number classes, `Boolean`, `Char` and `String` are typed by the
  walk. The wider operand decides the type of an arithmetic operator,
  and nothing is narrower than `Int`: `Int + Long` is a `Long`, and
  `Byte + Byte` and `-byte` are an `Int`. `Char - Char` is an `Int`,
  `Char + Int` is a `Char`, the unsigned classes promote among
  themselves to `UInt` or `ULong`, and a `String` concatenation is a
  non-null `String`. When the other operand is of no built-in type, the
  operator is a convention call on the built-in receiver: `2.0 * v`
  calls `operator fun Double.times(v: V)`.
- **Members through an extension receiver
  (`resolve::member_type_on_extension_receiver`)**: In an extension of
  `Row<String>`, a member of `Row<T>` named without a receiver has the
  receiver's type arguments: `value` of type `T` is a `String`
  (`REQ-2259`). The member lookup and implicit-self substitutions read a
  function-typed receiver through its parameterized `FunctionN` or
  `SuspendFunctionN` class (receiver lookup), so an implicit `invoke()`
  on an extension receiver of type `() -> Box<String>` yields
  `Box<String>`, including when the receiver type is a type alias or a
  type variable with a function bound. Bound collection
  (`declared_bounds.rs`) takes the parameterized class view of each
  Kotlin function bound, including a suspend function bound. Extension
  overload applicability uses the same parameterized class view and
  excludes incompatible function signatures (`SPC-0550`). The function
  type's written signature also supplies the result of an explicit
  `this.invoke()`. `this` outside a class, an extension and a function
  literal with a receiver names nothing and is of an unknown type.
- **Index read** (`vlie-inference-expressions`, `expression_lookup.rs`):
  `Expr::Index` dispatches to `infer_index`, which types array indexing
  (`arr[0]`) from the array's element type and otherwise as the call of
  the receiver's `get` operator (`REQ-2262`).
- **Calls of function values (call completion)**: A call of a local
  `fun`, or of a local, parameter or property of a function type, is
  typed as the function type's return type. Of several local functions
  of one name in sight, the call means the nearest whose parameters
  accept its arguments. Arguments are matched to parameters by name and
  position, and a parameter with a default value can be left out. The
  call's type is unknown when none does. A `vararg` parameter is an
  array in the function's body and takes each argument by its element
  type. An argument of the call of a value of a function type takes its
  expected type from that type's parameter, whether the value is called
  by its name, through a receiver or as `it`: in `it { it.size() }` with
  `it` a `((Box) -> Int) -> Unit`, the inner `it` is a `Box`. An
  argument of the call of a value of a class type takes it from the
  member `invoke` operator of the class, so the branches of
  `sink(if (c) box() else box())` are what `invoke` takes. A type
  parameter gives the `invoke` of its bound, and a smart cast that of
  the type it gives. A value whose class has no accessible member
  `invoke` that takes the arguments by their number and names leaves the
  expected types to a function of the name, and a member function that
  doesn't take them leaves them to a property of its name. A property of
  a generic class is called with the type arguments of the implicit
  receiver it is read from. An argument of the call of a property that
  only a Java getter gives has no expected type. An argument of an
  extension called on a written receiver, or of an extension `invoke`,
  has one only when the call passes a lambda or a reference. An argument
  of a compiled function's `vararg` parameter takes the array's element
  type, unless it is a spread.
- **Callable references (`vlie-inference-expression-disambiguation`)**:
  Kotlin callable references resolve as postponed atoms of the enclosing
  call against the expected function, reflective (`KFunctionN`,
  `KSuspendFunctionN`, `KProperty0`/`1`, `KMutableProperty0`/`1`,
  `KCallable`, `KFunction`, `KProperty`, `KMutableProperty`,
  `kotlin.Function`), or Kotlin SAM type (`SPC-0550`). Bound references
  (`x::f`, `x::prop`, `x::ext`, `outer::Inner`) evaluate their receiver
  expression standalone and omit the receiver parameter. A singleton
  classifier, including an explicit companion object, binds its instance
  members and extensions and also searches its classifier scope for
  static members and non-inner nested constructors. Unbound references
  (`T::f`, `T::prop`, `T::ext`, `Outer::Inner`, `Obj?::ext`) prepend the
  qualifier receiver parameter (instantiating an unparameterized generic
  qualifier from the expected first parameter when available). A
  nullable qualifier is a type even when its name denotes a singleton.
  Static references and non-inner nested constructors omit the receiver
  parameter. Unqualified `::name` resolves local function declarations
  (including generic local functions, while rejecting local variable
  bindings), top-level and enclosing-class functions and properties, and
  accessible constructible class constructors via
  `call::kotlin_constructor_candidates` (`::Box`, `::GenericBox`,
  preserving constructor-owned type parameters and inner-class enclosing
  types), reporting `K06012` on annotation classes. The shared
  constructor collector retains access rejection information for
  references. With no visible callable candidate, a known hidden
  constructor reports `K04002`; a visible constructor of an abstract or
  sealed class reports `K14031` or `K14032`. Generic function, generic
  extension, and generic constructor references infer their type
  arguments from the expected parameter types and concrete return type
  through the Kotlin constraint solver. Parameter matching checks the
  full declared signature first (with any `vararg` slot taking its
  Kotlin array type, supporting non-trailing `vararg` with required or
  defaulted trailing parameters, and optionally omitting trailing
  defaults) before falling back to `vararg` element expansion when all
  parameters after the `vararg` slot have defaults. Against
  non-reflection expected types, callable references also adapt by
  coercing return types to `Unit`, converting non-`suspend` functions to
  `suspend` function types, and aligning receiver-function types with a
  leading parameter. Reflective targets enforce family
  (`KFunction`/`kotlin.Function` vs `KProperty`/`KMutableProperty` vs
  `KCallable`), mutability (`var` for `KMutableProperty*`), invariance
  of `KMutableProperty*` value types and projections via
  `SubtypeChecker`, and reject adapted references. Standalone references
  produce their `KFunctionN`/`KSuspendFunctionN` or
  `KPropertyN`/`KMutablePropertyN` class during inference, as in
  `val p = x::prop` or `x::prop.isInitialized`, which is retained by
  inferred locals and properties and is what the member access
  `Node::children.getDelegate(node)` looks in. A bound reference to a
  `lateinit var` has type `KMutableProperty0<V>`, a subtype of
  `KProperty0<V>`. This supplies the receiver of the standard library's
  `KProperty0<*>.isInitialized` extension of type `Boolean`. An inferred
  getter returning that expression keeps the same type. A reference to
  an extension function has the intersection of that class and the
  extension function type (`matching::standalone_type`), so
  `val f = Int::ext` takes both `f.name` and `2.f()`. A lambda's `it`
  and `this` are called on a receiver in the same way, `2.it()`. A
  reference to a member or a property has no such receiver. A type
  parameter expects no function type either: call inference relates the
  reflective class to it (`callable_ref::reflected_type_for_target`), so
  `id(x::prop)` returns a `KMutableProperty0` and `listOf(::f)` a list
  of `KFunctionN`. A parameter of a function type takes the function
  type, and once the call is solved the reference is typed against the
  parameter of the chosen function (`finalize_callable_ref_args`), so
  `val f: (Int) -> Int = id(::g)` converts it. A function-type target
  can type the reference as a function, and adapted references have
  plain function types. A single non-generic reference that fails target
  matching retains its declared reflective signature for constraint
  solving and mismatch diagnostics. Candidate collection and read-only
  target checks probe implicit return types without recording
  implicit-return edges until a candidate is selected, and track
  completeness across qualifiers, enclosing-class supertypes, bounds,
  receivers, and declarations. Receiver types with errors or inference
  variables, and receiver shapes without an applied class for member
  lookup, leave completeness unknown. Qualified array receivers use
  their applied class view; an unqualified reference requires a resolved
  applied type for each implicit receiver. A local function whose
  candidate signature cannot be constructed also leaves completeness
  unknown. Candidate selection prefers unadapted matches over adapted
  ones, members over extensions, fewer omitted defaults, and strictly
  more specific parameter types (including numeric preference and
  non-generic over generic for mutually specific signatures). Extension
  specificity includes the declared extension receiver, independently of
  the qualifier type that supplies the unbound reference's first
  parameter. Local and captured functions supply their receiver from
  their declared type. The signature comparison uses the same generic
  constraint solving as ordinary Kotlin calls (`SPC-0550`), including
  the receiver comparison between generic and non-generic extensions.
  Incomparable or tied winners report `K06008` when complete rather than
  `K11003`. A function value does not adapt. An integer or
  floating-point literal passed beside a reference (`ap(1, ::conv)`)
  takes the reference's parameter type when it fits. An overloaded
  reference whose complete concrete candidates fit no overload of a
  concrete expected callable type reports `K11003`; an overloaded or
  generic reference with no expected callable type has an unknown type.
  The name of an `object` before `::` is a value, so its reference is
  bound; only a class name (`receivers::class_qualifier`) leaves the
  receiver as the first parameter.
- **Qualified class names (expression disambiguation)**:
  `java.math.BigDecimal.ONE` names the class through its package unless
  a value or a type in scope is named like the package's first segment.
  An extension, such as the `java` property of `kotlin.jvm`, hides none.
- **Kotlin contracts (`vlie-declaration-index/src/contracts.rs`,
  `vlie-hir-queries/src/contracts.rs`,
  `vlie-inference-contract-attribution-kotlin/src/contracts.rs`,
  `vlie-inference-flow-attribution/src/contract_returns.rs`)**: Both
  decoded `@kotlin.Metadata` contracts (`TypeDecl::member_contract`,
  with non-zero `ProtoBuf.Effect.condition_kind` filtered in
  `vlie-library-index`) and source `contract { ... }` blocks in
  functions and property getters (`vlie_hir_queries::function_contract`,
  a bounded Salsa query guarded by `kotlin.contracts` import, package,
  or qualification so files without contracts never trigger a full
  parse) normalize to `vlie_def::ContractEffect` (`CallsInPlace` and
  `ReturnsImplies`). At a resolved Kotlin call, `apply_return_contracts`
  aligns call arguments to value parameters through
  `vlie_def::map_kotlin_call_args` (excluding the synthetic `$this`
  parameter on source file facades), resolves `is`/`!is` target types in
  the callee's own scope (`resolve_kotlin_member_type_ref` /
  `resolve_top_level_contract_type`, preserving Kotlin nullability) with
  method and owner class type-argument substitution. A member call
  substitutes the owner class parameters from its selected dispatch
  receiver, or an owner-compatible implicit receiver when no dispatch
  was recorded. A member extension's written receiver supplies its
  extension parameters. Resolution retains modeled Kotlin builtin types
  without a library declaration and completes bare generic targets from
  the narrowed argument through `vlie-inference-type-lookup`,
  `bare_type.rs`, and walks `&&`/`||`/`!` conclusions with an explicit
  worklist (`REQ-2257`, `REQ-9889`). Reads of resolved source and
  bytecode Kotlin properties use the selected getter's effects through
  the same return-effect transfer with no value arguments. The labelled
  extension receiver (`this@property`) or member receiver maps to the
  receiver expression, and target types resolve in the property's
  declaration scope, canonicalized in the caller's compilation view,
  with extension, dispatch, and enclosing receiver type arguments
  substituted. The property read establishes facts only about the
  receiver it reads, on the matching result branch. Unconditional
  `returns() implies` effects narrow `ctx.refinements` immediately after
  the call or getter read (including null-result implications of a
  mapped local argument and non-null argument transfers through
  `non_null_facts` for `requireNotNull`/`checkNotNull` and boolean
  parameter arguments such as `require(cond)` and `check(cond)`, which
  apply `narrowings_of(cond)`). Conditional `returns(true)`,
  `returns(false)`, `returns(null)`, and `returnsNotNull()` effects are
  recorded in `InferenceContext::call_contract_narrowings` and consumed
  by `non_null_facts`, `extract_narrowings` (`if`, `while`, `&&`, `||`,
  `!`, `== null`, `!= null`, boolean literal comparisons, subjectless
  `when`, and nested boolean contracts), `assume_expr_non_null` (`?.`,
  `?:` with a diverging fallback, and `!!`), `assume_expr_null` (Elvis
  fallback), non-null type tests and casts, and `when` subject arms.
  Source `callsInPlace` effects feed `in_place_lambdas` and
  `in_place_closures` through the same candidate intersection as decoded
  metadata contracts.
- **Suspend functions (expression attribution, callback attribution)**:
  Source and bytecode `suspend` function types carry
  `TypeKind::Function { suspend: true, .. }`.
- **Platform-type coercions (body entry)**: Flowing a `T!`
  (`Nullability::Unknown`) value into a Kotlin non-null return position
  emits `K46001` (`maybe_emit_return_platform_coercion`).
- **Assignment targets (expression attribution,
  `vlie-inference-candidate-mapping`, `setter_access.rs`)**: The target
  of `=` is typed as the variable it writes: its receiver is checked as
  a read's is, and no smart cast applies to the target itself. An
  indexed target types its receiver and index alone, as it is a call of
  `set`. Every write that calls a setter, `=`, `++`, `--` and a compound
  assignment that writes back, checks that the setter is visible
  (`K04003`). The property of a Java getter is written through the
  setter paired with it, and one with none is read-only (`K21002`,
  `SPC-0550`).
- **Java `@NotNull T` and platform type-parameter substitution**: Kotlin
  reads a parameter or result a Java class declares as a `@NotNull` type
  variable (its own or an enclosing class's) as `T & Any`, so a receiver
  `Box<String?>` or `Outer<String?>.Inner` takes and gives a `String`
  there and a `String?` for a bare `T` (`Candidate::from_declared`). An
  unannotated Java type variable (`Nullability::Unknown`) keeps its
  platform nullability for every non-null replacement and is nullable
  for a nullable one, whether the declaring class or an enclosing one
  declares it (`Type::with_platform_occurrence` in
  `substitute_owner_type_params`, SPC-0510), and so in a Java SAM
  signature (functional descriptor attribution). `java.util.function.*`
  SAM constructors still enforce their strict or warning
  return-nullability gate against the non-nullized SAM return type
  (`vlie-inference-call-selection`, `java_nullability_sam.rs`).
- **Java library nullness (`member_parameters/java_enhancements.rs`)**:
  `java.util.Optional` never holds null, so `Optional.of` takes a
  non-null value, `ofNullable` takes a `T?` and gives an
  `Optional<T & Any>`, and `of`, `ofNullable` and `empty` never give
  null.
- **Delegated properties and operator conventions
  (`delegate_contract_attribution.rs` and
  `iteration_and_component_conventions.rs` in
  `vlie-inference-expressions`)**:
- Local and top-level (`K16006`, `K16014`, `K16015`) and class member
  (`K16007`, `K16016`, `K16017`) `by <expr>` delegated properties check
  `provideDelegate` (arity 2), `getValue` (arity 2), and `setValue`
  (arity 3 for `var`), reporting a missing function (`K16006`,
  `K16007`), a function no call fits (`K16014`, `K16016`) or a
  `getValue` whose result isn't of the property's type (`K16015`,
  `K16017`), and report `K06015 KConventionCallAmbiguity` on ambiguous
  operator lookup. The type arguments of the delegate's type replace its
  class's type variables in what an operator returns. Each of the three
  that an operator can call is recorded in `operator_resolutions`
  (`SPC-0540`) at the delegate expression. Member lookup across
  multi-bound receivers merges supertypes in bound order, replacing a
  supertype declaration with an overriding subtype bound regardless of
  bound order and keeping the first bound's representative across
  unrelated bounds. Only `operator`-marked declarations satisfy delegate
  conventions: an unmarked `provideDelegate` is ignored as absent, while
  unmarked `getValue` or `setValue` functions do not qualify as
  applicable operators and report `K16014` or `K16016` (not `K18005`).
  `thisRef` (the instance a property is read through, `null` for a local
  or top-level one) and the value `setValue` stores choose among
  overloads, and the property argument rules out none. A lone candidate
  is recorded whatever its parameters; of overloads that inference can't
  tell apart each is recorded, and of overloads none of which takes the
  arguments none is. `setValue` has to return `Unit`, and the `getValue`
  of a local delegate a type its declared type can hold.
- `for`-loop (`iterator`, `hasNext`, `next`, arity 0) and destructuring
  (`componentN`, arity 0) conventions also check `K06015` via
  `iteration_and_component_conventions.rs`. Each of a `for` loop's
  `iterator()`, `hasNext()` and `next()` is a synthetic `Expr::Call` of
  its own (`SPC-0610`); an iterator type with neither `hasNext` nor
  `next` reports `K06004` for each, as kotlinc reports both.

- **Literal and template types (expression attribution)**: In a Kotlin
  file, `.kt` or `.kts` script alike, a string literal, a string
  template, a character literal and a boolean literal type as
  `kotlin.String`, `kotlin.Char` and `kotlin.Boolean`. Java string
  concatenation types as `java.lang.String`.

### Suspend lambdas across the classpath boundary

Kotlin compiles `suspend` lambdas via CPS transform, turning
`suspend CoroutineScope.() -> T` into
`kotlin.jvm.functions.Function2<CoroutineScope, Continuation<? super T>, Object>`
in JVM bytecode while preserving the `suspend` flag and
`kotlin.ExtensionFunctionType` annotation in `@kotlin.Metadata`.

- **Metadata-backed suspend function types (`vlie-library-index`,
  `vlie-declaration-index`, `vlie-inference-bodies`)**:
  `KotlinType::function_arguments`
  (`vlie-library-index/src/kotlin_model.rs`) unwraps any CPS
  `Continuation<R>` and `Any?` tail on a `suspend` function type, and
  `kotlin_types::declared`
  (`vlie-declaration-index/src/decl_provider/kotlin_types.rs`) lowers it
  to `TypeRef::Function` with `suspend: true` and any extension receiver
  (marked by `kotlin.ExtensionFunctionType`) separated from positional
  parameters. For bytecode supertype type arguments, `state_nullness`
  (`vlie-declaration-index/src/decl_provider/kotlin_types.rs`) lowers
  function types from `KotlinClassInfo::supertypes` into
  `SupertypeTypeArg::Function` with the same `suspend` and receiver
  separation, and `supertypes::type_arg_from_supertype_arg` surfaces
  them as `TypeKind::Function` in Kotlin mode while projecting back to
  JVM `FunctionN` for Java callers. In Kotlin mode
  (`SourceView::Declared`), `vlie-inference-bodies` reads bytecode
  parameter types through `TypeDecl::kotlin_value_parameters` for
  functions, methods, generic constructors
  (`diamond_constructor_candidates`), callable references, and parameter
  nullability checks, surfacing classpath `suspend` lambda parameters —
  including those substituted through supertype type arguments — as
  `TypeKind::Function { receiver, params, ret, suspend: true }`
  (`REQ-2263`, `REQ-2264`). That keeps the extension receiver apart from
  positional parameters so lambda bodies resolve implicit `this` members
  and constrain `R` directly. Java callers continue to read the raw JVM
  `FunctionN` descriptor with `Continuation` as an ordinary parameter.
- **Trailing-lambda alignment and partial-solution argument mapping
  (candidate mapping and call completion)**: Both `resolve_call_targets`
  and `positions_candidates_disagree_on` share the same mapped candidate
  collector (`call_candidates` / `receiver_member_candidates`),
  projecting Kotlin bare, member, inherited-member, extension, and
  constructor candidates (across both source `ParamItem` declarations
  and Kotlin bytecode `@kotlin.Metadata` records) into call-argument
  order through `kotlin_call::apply_expected_argument_mapping` (backed
  by `vlie_def::map_kotlin_arguments`) before arity/applicability
  filtering, disagreement comparison, and partial solving
  (`generic_param_types`). Named and reordered arguments, omitted
  defaulted parameters, non-trailing `vararg` spans (supplying array
  expected types to named or `*spread` `vararg` arguments), and trailing
  lambdas therefore align with their formal types across signature
  resolution and overload disagreement detection (including the recovery
  fallback), and concrete plain-argument types narrow potentially
  applicable candidates before callbacks are scheduled (`SPC-0550`). The
  receiver-member priority check also uses those known plain arguments
  before choosing a callback target, for both implicit and explicit
  receivers. A member whose arguments cannot fit leaves the applicable
  extension available to supply the trailing lambda's receiver and
  parameter types (`REQ-7341`). When no applicable candidate exists, the
  member remains available for call recovery. Spread arguments (`*arr`)
  unwrap to their array element type when paired against an
  element-typed `vararg` placeholder during partial solving. For Kotlin
  calls whose callee exposes no parameter metadata and supplies fewer
  arguments than declared parameters with a trailing lambda,
  `align_expected_to_args` aligns the trailing lambda to the **last**
  parameter before partial solving, disagreement comparison, and
  postponed-variable detection so omitted leading parameters with
  defaults (as in `runBlocking { 42 }`) do not misalign the lambda
  against parameter 0 (`REQ-2265`). Source `ParamItem` declarations also
  record explicit defaults.

### Smart casts (`InferenceFlow`)

The forward walk in `vlie-inference-bodies` keeps path facts separate
from the declared types in `InferenceContext::binding_types`
(`REQ-8383`). An append-only `RefinementGraph`
(`vlie-inference-flow-facts/src/graph.rs`) associates expression entry
and exit points with persistent flow facts and reads structural
predecessors from the cached HIR graph. Deferred continuations, lambda
entries, and abrupt exits refer to graph nodes by `FlowNodeId`. Joins
derive their facts from incoming graph nodes, ignoring dead paths when
another path reaches the join. The type facts, alias relation and value
implications use separate shared maps and copy on write in `FlowFacts`.
Reachability belongs to the graph node and its incoming edges. The graph
owns pending branch continuations, try and loop regions, and the node
pairs for safe-call result facts. The `InferenceFlow` wrapper supplies
the transfer policy and subtype view. Inference publishes type-dependent
dead expression exits for the diagnostic CFG (`REQ-7900`).

```rust
pub(crate) struct InferenceFlow<'db> {
    db: &'db dyn Db,
    graph: RefinementGraph<'db>,
    view: vlie_def::ClassViewKey<'db>,
}

pub enum PropertyReceiver<'db> {
    Dispatch(TypeId<'db>),
    Classifier(TypeId<'db>),
    Extension(FunctionLoc<'db>),
    Lambda {
        owner: FunctionLoc<'db>,
        scope: ScopeIdx<'db>,
    },
}

pub enum NarrowRoot<'db> {
    Local(BindingId<'db>),
    Captured {
        owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    ImplicitIt(ParameterlessLambda<'db>),
    Property {
        receiver: PropertyReceiver<'db>,
        name: smol_str::SmolStr,
    },
    Receiver(PropertyReceiver<'db>),
}

pub enum NarrowTarget<'db> {
    Local(BindingId<'db>),
    Captured {
        owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    ImplicitIt(ParameterlessLambda<'db>),
    Property {
        receiver: PropertyReceiver<'db>,
        name: smol_str::SmolStr,
    },
    Receiver(PropertyReceiver<'db>),
    Qualified {
        root: Box<NarrowRoot<'db>>,
        segments: Box<[smol_str::SmolStr]>,
    },
}

pub(crate) enum Narrowing<'db> {
    IsType(Type<'db>),
    IsNotType(Type<'db>),
    NotEqualTo(WhenCase<'db>),
    NotNull,
    Null,
}
```

#### Facts and writes

- `resolve_narrow_target` keys a local by its binding, a lambda's
  implicit parameter `it` by the lambda that takes it, so a fact holds
  in the lambdas nested in it, and a property by its specific implicit
  receiver identity (`PropertyReceiver::Dispatch(TypeId)`,
  `PropertyReceiver::Extension(FunctionLoc)`, or
  `PropertyReceiver::Lambda { owner, scope }`, or declaring owner for
  non-instance properties such as top-level file-facade properties) and
  name. A bare `p`, `this.p` and a labeled `this@label.p` share facts
  only when they select the same receiver, including when a local or
  anonymous class reads an inherited property on an outer lambda
  receiver. Two nested receivers of the same class — an extension
  receiver beside a class dispatch receiver or two nested scope-function
  lambdas of one class — carry distinct receiver identities and never
  share facts. Reads use the resolved path, and the write prepass uses
  the same value lookup before the path is typed. Local and captured
  value binding scans use `BodyScopes::local_named` and
  `BodyScopes::variables_named` to skip local functions, which do not
  identify variable places. The property a call names has the key a read
  of it has (`callee_narrow_target`), so a guard narrows the value the
  call invokes. The scope tower gives each property a call can mean with
  the receiver that supplies it (`CalledOn`), for the expected types of
  the arguments and for the call itself. Where a nearer receiver of the
  same class has a property the call can't invoke, the one further out
  keeps its own facts. A read under a smart cast of a receiver records
  its receiver, because a condition is analyzed for its facts after the
  casts of its operands are gone. The member read checks stability as
  described in `SPC-1680`.
- An implicit receiver is a place of its own (`NarrowTarget::Receiver`),
  so a type test, a cast or a null check on `this` or `this@label`
  narrows it. Nothing writes it. `Expr::This` reads the narrowed type,
  and `lexical_receivers` gives every name without a receiver the same
  one. `vlie-name-resolution` searches a receiver's declared type only,
  so a narrowed receiver is also asked for its members. A property read
  asks it in its place in the tower (extension property attribution and
  candidate preparation). A call asks before the scope lookup
  (`member_call_receivers`): while a smart cast is in force, every
  receiver out to the outermost narrowed one is asked there, innermost
  first, so a nearer receiver that has the name, narrowed or not, still
  answers it (`SPC-0550`). Each receiver identity carries its own facts.
- A field access `a.b`, and a longer chain such as `this.a.b.c`, is
  keyed as a flat `Qualified` place (`NarrowRoot` plus a non-empty
  segment slice, `narrow_places::qualified_target`) without waiting for
  typing, so the write prepass resolves chains too and cloning,
  comparing, hashing, and dropping stay non-recursive (`REQ-9889`). A
  resolved classifier qualifier is a root, not a property chain through
  package and enclosing class names. An object or explicitly named
  companion uses its dispatch identity; an imported property uses the
  declared property name, including aliases. A class name selecting its
  companion is a distinct qualifier receiver, as in FIR. Enum entries
  are stable property reads, and a qualified entry and an imported entry
  keep their distinct receiver paths. A successful non-null assertion
  keeps the identity of its operand, so `a!!.b` and `a.b` identify the
  same property. Only after confirming a Kotlin non-assignment read has
  an active narrowing does `narrow_places::receiver_chain_stability`
  judge the chain: each intermediate receiver must be a local that no
  closure reassigns, the implicit `it`, an immutable captured local, a
  resolved classifier qualifier, an enum entry, or a Kotlin member
  property. When every receiver and the leaf property are stable, the
  chain narrows; when any property along the chain or at the leaf is
  unstable, the read reports its stability code naming that offending
  property (`SPC-1680`); an untrackable intermediate receiver keeps the
  read at its declared type. A write to a place clears the facts of
  every place read through it (`NarrowTarget::is_within`), so
  `o = other` ends a smart cast of `o.inner.text`.
- `extract_narrowings` walks conditions with an explicit worklist. A
  Kotlin `x is T` supplies `IsType(T)` on success and `IsNotType(T)` on
  failure. A negated test swaps the facts. Pattern bindings receive the
  same pair. Java applies the facts only to pattern bindings (JLS
  15.20.2, `REQ-2250`). Equality (`==`, `===`, and the equal outcome of
  `!=` or `!==`) with a non-null literal supplies the other operand's
  `non_null_facts` regardless of its type. For two non-literal operands,
  Kotlin supplies the fact to the other operand when exactly one has a
  resolved non-null type. Before language version 2.5 that is any type
  without a nullable marker, Java platform types and unmarked type
  parameters included. From 2.5 on it is a type that cannot hold `null`:
  neither a platform type, other than that of a Java constant field, nor
  a type parameter whose bounds all admit `null`. Kotlin lowers both
  literal strings and interpolated templates as `StringConcat`; the
  synthetic literal text parts distinguish a string literal from an
  interpolation. Interpolated templates follow the typed rule.
  Subject-based `when` entries use the same rule for both their subject
  and their condition value. An explicitly nullable type or unresolved
  expression supplies no such fact. Equality accepts nullable operands,
  so a read with an unstable smart cast keeps its declared type for the
  comparison, including the nullability of a safe-call result. Writes in
  the right operand invalidate facts about the left operand's affected
  places (`REQ-2251`, `REQ-2252`).
- A published type approximates a captured one to its bound.
  `vlie-inference-constraints`'s `captured_type` tells for each `when`
  subject, or the initializer of one that the `when` declares, whether
  its value has a captured type (`InferenceExtras::captured_subjects`).
  A member read or called on a value captures the projections of the
  receiver and of its enclosing types, an index captures those of an
  `Array`, a `vararg` and a Java array being an `Array<out E>`, and a
  call whose own type argument solves to a captured type keeps it. The
  captured type goes on through a chain of members, safe calls and
  called function values. A local, a branch, `!!`, `?:` and an argument
  of a type that takes more than the captured one approximate it, and
  the argument of a parameter declared `out` isn't captured (REQ-1177).
- A comparison with a Kotlin value of the type `Nothing?`, on either
  side, or as the subject or a condition of a `when`, is one with `null`
  (`null_comparison_subject`). It gives the facts that the literal
  gives, unless the right operand assigns the left one's place
  (`REQ-2251`).
- The conditions of a `when` test the value that its subject had when
  the `when` began
  (`vlie-inference-flow-attribution/src/when_facts.rs`). A condition or
  a guard that assigns the subject's place, or a place that a fact about
  the subject names, ends what that condition, the other conditions of
  its entry and every later entry tell of the place, where they match
  and where they fail. A condition's own value keeps the facts that a
  later assignment doesn't reach, and an assignment in an entry's body
  reaches no other entry. For a compiler before 2.2.0 a condition after
  the assignment still tells of the subject's own place (SPC-0180)
  (`REQ-2251`).
- Equality also gives each Kotlin operand the type of the other
  (`vlie-inference-flow-attribution`, `equality.rs`) on the equal
  outcome of `===`, `==`, their negations and a `when` condition, whose
  subject is the left operand. Equality with a non-null subject also
  establishes that a nullable condition value is non-null on a match.
  The redundancy check treats the operands' type parameters as rigid, so
  distinct parameterizations of a generic type contribute their
  respective types to the intersection. `===` always does. `==` does
  when the `equals` of the left operand accepts no value of another
  class: its type, or a bound or component of it, is `String`, an enum
  or a final class whose `equals` is that of `Any`; a function of that
  name with other parameters or a receiver replaces none. A data, value
  or `expect` class, a number, `Char`, `Boolean`, an open class and a
  class that inherits another `equals` don't count. For a compiler
  before 2.4.0 a left operand of a type parameter's type always counts
  (SPC-0180). Two operands that are both marked nullable, a right
  operand that is a literal and an unresolved operand give no type, and
  a write to the left operand's place in the right operand ends its fact
  (`REQ-2251`).
- `non_null_facts` transfers a proven non-null Kotlin expression result
  to the place it reads and through its safe calls and safe casts. Only
  a safe cast applied directly to a place, including a safe-call
  selector's place, establishes its non-null target type through
  `IsType`. An outer cast of a cast result proves that the inner result
  is non-null. A resolved modeled Kotlin builtin can give the same type
  fact without a classpath declaration. Safe-call facts come from the
  chain's last selector's exit, so writes invalidate earlier facts about
  the written place or its descendants. The transfer applies ordinary
  stability checks at each read. A null result gives no fact about the
  cast's success. On a diverging Elvis continuation
  `elvis_non_null_facts` also establishes the fact from a safe cast of
  the source receiver across selector writes, as kotlinc does
  (`REQ-2251`, `REQ-2252`, `REQ-2257`).
- **Local variable dataflow implications (`VariableImplications`,
  `post_let`)**: The flow stores condition and null implications
  (`on_true`, `on_false`, `on_not_null`, `on_null`) on the value's
  representative. An immutable local initialized from a Boolean
  condition, safe call, safe cast, contract call, or property getter
  with a contract records the outcomes of its initializer. Copies of a
  condition share the value's implications. A typed local initialized by
  a safe property read retains the receiver fact without aliasing the
  property. `extract_narrowings`, `non_null_facts`, `type_facts`,
  `assume_expr_null`, and subjectful `when` use the same relation. A
  cycle-guarded worklist transfers transitive non-null implications.
  Writing a place ends facts and implications of its old value unless a
  surviving copy still holds that value; joins keep implications that
  hold on both paths.
- A class declared in a body starts from the facts that hold at its
  declaration (`vlie-inference-type-attribution`, `class_facts.rs`): the
  members of an object literal or a local class keep a guard's smart
  cast of a captured value, of a property read through it, and of an
  implicit receiver. A local's type fact is a candidate at a member
  read. The member tests the declaring body's capture relation in
  resolution order and settles the same stability demand as a local
  read. Facts about properties read through a reassignable local require
  stable receiver identity. Direct anonymous-object initialization
  records that entry before the constructor runs. Its separately
  attributed `ClassInit` normal exit supplies an `InitializerFlow` for
  captured places. The creating walk translates captured roots to their
  caller identities, ends old value identities on writes, and restores
  the normal-exit facts and aliases. Member revalidation uses the same
  explicit lexical environments as captured writes; method and
  local-class bodies retain their deferred semantics.
- `IsType(T)` selects a subtype or forms an intersection. When Kotlin
  `T` excludes null, the original type in the intersection is also
  non-null. `IsNotType(T)` records exclusion while preserving the
  effective type, including any positive narrowing. It cannot trigger a
  stability diagnostic by itself.
- `NotEqualTo(case)` records that a place compared unequal to a value a
  `when` subject can have: the unequal outcome of `==`, `===`, `!=` or
  `!==` between places and values, of a comparison with a `Boolean`
  literal, and a failed value condition of an unguarded `when` branch.
  The case (`WhenCase`: a `Boolean`, an enum entry or an object) is
  named apart from any body (`when_case`), so it holds in the members of
  local classes too. It casts nothing. With `IsNotType`, it says what
  the subject of a later `when` can't be: the walk records both for the
  subject as `InferenceResult::ruled_out`, from language version 2.3 or
  under `-Xdata-flow-based-exhaustiveness`
  (`DataFlowBasedExhaustiveness`), only for a subject that is a stable
  sink (`narrow_places::is_stable_sink`). A local or captured local that
  a closure writes is judged as a smart cast of it is, once the in-place
  closures are known, as a read that needs the variable's identity: any
  such write breaks it, also one that keeps the type.
- An untyped Kotlin local initialized from a stable place, or a local
  assigned a stable place, is an alias of its representative. A declared
  type on an initializer creates a distinct value. A delegated local
  read obtains a value from the delegate, so delegated locals are
  excluded as identity sources and destinations. Aliases of aliases
  refer directly to the representative. Qualified reads use the
  representative of their receiver, with properties of an implicit
  `this` and the same properties through a receiver copy sharing a key.
  A write to a copy ends that copy's identity. A write to the
  representative transfers facts of its old value to the oldest
  surviving copy. A join retains common directed identities and classes
  with a shared surviving ancestor. Copies made from distinct sources on
  different paths establish no new identity at the join. A safe call
  retains facts through surviving names of each represented value. An
  unstable alias cannot establish a guard fact about itself or its
  source. Its read takes the facts of its representative, and capture
  stability judges whether its typed narrowing remains valid. A guard on
  an inferred nullable alias that a closure can reassign therefore
  leaves its property receiver nullable (`K12004`); the same guard on an
  explicitly typed local establishes a candidate smart cast, whose
  capture stability check reports `K17005` when the closure can store
  null. Class members start with the alias relation in force at their
  declaration. An implicit lambda parameter visible at that declaration
  uses the class-relative `Enclosing` identity. If the parameter is
  shadowed, its retained facts transfer to the oldest surviving named
  copy.
- With `ContextSensitiveResolutionUsingExpectedType` enabled, a bare
  literal condition of a Kotlin `when` resolves against the subject's
  enum constants or singleton objects reached through sealed subtype
  edges, using source declarations or class-file metadata. Ordinary
  values compatible with the subject type win. A unique shorthand
  records the resolved enum member or the object's own applied type and
  path resolution (REQ-8525, SPC-1570).
- A branch of a Kotlin `when` narrows the subject's place, including the
  place a safe-call selector reads, by `is T` or `null`. Matching a
  non-null type test, a non-null literal, or a non-literal equality
  condition when only the condition's type lacks a nullable marker, or
  failing the `null` condition, transfers the subject's non-null result
  to its source places. When a branch has no guard, its failed
  conditions narrow the branches after it. Several conditions of one
  branch keep the facts common to their matching paths, including the
  common supertype of the tested types and non-nullness when each
  condition proves it. A subjectless `when` tests its branch conditions
  in order, as successive `if`s do: a branch sees each condition before
  it fail, and the code after a `when` whose branches all leave sees
  every condition fail.
- A comparison with a null literal or a value known to be null
  establishes `NotNull` on the unequal path and `Null` on the equal
  path. A null-only value meets its declared type with Kotlin's
  `Nothing?`, so it fits any nullable parameter and retains its declared
  members for access checks. A capturing write that can break the
  null-only smart cast prevents using that read as a null proof. A
  subjectful `when` matching a known-null value applies the same facts.
  Equality with a non-null literal establishes `NotNull` on the equal
  path regardless of the other operand's type. For two non-literal
  Kotlin operands, the equal path establishes it on the other operand
  when exactly one type lacks a nullable marker. After a successful
  `x!!`, both the expression and subsequent reads of the target are
  non-null (`REQ-2251`). `NotNull` strips nullable and platform
  nullability by making every component of an intersection non-null, as
  FIR does. A non-null guard on a null-only value keeps `Nothing` as an
  intersection component, so the impossible branch can use that value at
  any expected type while retaining its declared member scope. For a
  potentially unstable captured local, `!!` accepts the declared operand
  type and computes its non-null result. A stable narrowing contributes
  its type to the result. When stability is undecided, a consumer that
  needs the narrower result demands a stability check, settled when
  closure classification is complete (`SPC-1680`).
- Simple and compound assignments and prefix and postfix increments and
  decrements clear every fact for the resolved target after operand
  evaluation (`REQ-2252`). In Kotlin the written value then smart casts
  a local variable (`flow::narrow_to_assigned`, `REQ-2258`): to the
  value's type when that is a subtype of the declared type, and to a
  non-null value when only that is known. After `x += 1` and `x++` the
  value is the operator's result, and an assignment operator
  (`plusAssign`) writes nothing and keeps the facts. A `null` or unknown
  value and a property get no such smart cast. An assignment establishes
  the candidate narrowing on a local or captured local; each subsequent
  read judges capture stability at its own position. An initializer
  casts no variable that declares its type. The capture scan
  (`refinements/writes/scan.rs`) records each write of a mutable local
  from a closure: the lambdas and local functions around it that the
  local's scope strictly encloses, or a deferred member body of a class
  the body declares, which `vlie_hir_queries::inner_class_bodies` lists.
  A body without a lambda or member placement skips the lookup of writes
  on later closure continuations. Each candidate identifies the
  performing body and write expression. The first inference stage
  records the assigned value type (the write-back result for updates),
  and the completing stage loads those grounded types from this body and
  its member bodies and revalidates member values against the completed
  lexical environment. A candidate invalidates a needed narrowing when
  its stored type fails the flexible Kotlin subtype check or is
  unresolved at the read. A resolved error type supplies no additional
  stability error. An assignment operator does not write back, so it
  supplies no type proof for capture stability. An update operator
  callable on the declared receiver requires no smart cast when the same
  operator is selected on that receiver. Capture alone does not make an
  absent operator's selection unknown, so a resolved assignment operator
  can still be selected when its value operator is absent. A direct
  untyped local copy requires identity stability and takes the declared
  type when an escaping reassignment can change the copied local. A
  direct anonymous-object `init` block or property initializer runs in
  place when constructed and counts only through its enclosing lambdas;
  a deferred member body enters at the outermost non-in-place enclosing
  lambda or else at the class declaration. A write counts from where the
  outermost of its lambdas that its callee doesn't run in place
  (`in_place_closures`,
  `vlie-inference-contract-attribution-kotlin/src/contracts.rs`) is
  entered, and a write all of whose lambdas run in place, as in
  `run { x = "a" }` or an inlined lambda, is a write of the code around
  it. Receiverless calls and calls with a known receiver and contract
  candidates are preclassified before the walk
  (`contracts::preclassify_in_place_closures`). On visiting a call, its
  lambda arguments complete classification even when no contract
  candidate exists; without an in-place classification they count as
  escaping. Demanded `K17005`/`K17006` stability checks settle at
  `InferenceContext::fixup` once every call in the body is classified
  (`SPC-1680`).

- `InferenceResult::smart_casts` lists the Kotlin reads whose type a
  narrowing changes: a local, a captured local, a property, the implicit
  `it`, or a value called by name. A narrowing that the declared type
  already satisfies is not listed, nor is one that is impossible (a
  local that a capturing write makes unstable at that read, or an
  unstable property).
- A type test narrows a non-null property directly when the property is
  stable (`SPC-1680`). A read of an unstable non-null property keeps its
  declared type so uses that only need it stay silent, and records an
  `UnstableTypeTest` so a field access, call receiver (tried before
  wrong-arity recovery on the declared type), call argument, or typed
  initializer that fails on the declared type and succeeds on the
  narrowed type reports the property's stability code instead.

- A call of a value reads it as any other read does. A local, a captured
  local, a stable member property named bare, through `this`, or through
  a stable qualified receiver (`c.fixed()`), and the implicit `it` of
  `it()` are called at their narrowed type, so
  `if (x is () -> Unit) x()` is a call. An unstable member-property
  callee keeps its declared type unless the invocation fails on the
  declared type and applies on the narrowed type (`TypeKind::Function`
  or `operator fun invoke`), in which case it commits its stability code
  non-speculatively (`invoke::invoke_member_callee`, `SPC-1680`).
  `InferenceResult::value_callees` holds the local a call names.
- A Kotlin callee is read before the arguments of its call.
  `InferenceContext::callee_facts` keeps the facts in force after the
  receiver and before the arguments, and the callee's type, its smart
  cast and `K12006` come from them, so `g(g!!)` still calls a nullable
  `g`.

#### Joins and divergence

- `freeze_point` retains an immutable graph point by its `FlowNodeId`.
  `follow_point` starts a successor at that point. `fork_condition`
  attributes both structural `Outcome` points and follows the selected
  branch. `defer_continuation` queues a graph node and
  `follow_continuation` resumes it. `join_continuation` joins the
  incoming flow states using `merge_facts`, keeping their exact common
  facts and ignoring dead edges when a live edge reaches the join.
  Kotlin joins also retain `NotNull` when both reachable paths exclude
  null, including when a type fact on one path and a null check or a
  different non-null type fact on the other establish it. A bounded
  worklist proves Kotlin types exclude null through their shape: an
  intersection or type parameter needs a component or declared bound
  that excludes null, including `T & Any`. A flexible type or capture
  needs a non-null upper bound. Nullable types, unresolved inference
  variables, errors, and unknown bounds supply no proof. The modeled
  non-null `kotlin.Any` counts as a known type. The same predicate
  determines whether an assignment establishes non-nullness or a type
  fact excludes null from its original type. Java joins retain exact
  common facts.
- An `if` joins the two exits. A missing `else` contributes the entry
  facts plus the condition's negative facts. When only one branch
  diverges, the other supplies the continuation (`REQ-2254`,
  `REQ-9302`). A Kotlin cast `x as T` that completes narrows its target
  to `T` for what follows, so `other as Holder; other.bytes` reads a
  `Holder`. A safe cast requires a proven non-null result. Only the
  not-null `Nothing` proves divergence: `TypeKind::Never`, or the
  `kotlin.Nothing` class a class file's function returns, such as
  `error(..)` (`Type::is_nothing`,
  `vlie-inference-context::utils::is_never`). Kotlin and Java null
  literals have nullable and unknown nullability respectively
  (`REQ-2256`).
- The right operand of `&&` or `&` sees the left's positive facts. For
  `||` or `|` it sees the negative facts. A true conjunction combines
  both positive sets and a false disjunction combines both negative
  sets, also when a negation exchanges those outcomes (`REQ-2255`). In
  Kotlin, a true disjunction or false conjunction keeps the facts common
  to the short-circuit path and the path that evaluates the right
  operand after the opposite left outcome. For each place the join
  intersects each path's positive type facts and computes their least
  upper bound using the shared type solver, including generic arguments,
  multiple shared interfaces, and type-parameter bounds, retaining
  non-nullness when both paths exclude null. The same join merges
  reachable branch, `when`, `try`, and loop exits. When the left operand
  has a live exit and the right operand cannot complete, the
  short-circuit outcome supplies the facts on normal continuation. An
  expression in an already dead context still combines its condition
  outcomes by these rules, and joins both paths for the continuation,
  including possible writes in the right operand. Completion analysis
  follows nested logical expressions and negation even when their result
  type remains Boolean. A literal `false` operand of `||` or `true`
  operand of `&&` retains the other operand's outcomes. This transfer
  applies to branch and loop conditions and to the next logical operand.
  A write in a later operand invalidates earlier facts for that target
  and every place read through it on paths that evaluate the operand
  (`REQ-2252`).
- The logical right operand, Elvis fallback, and safe-call operation
  join with their entry. Assertions and throw contracts in these regions
  cannot establish a fact on a skipped path, while a possible write
  still invalidates earlier facts.
- The type expected of a safe call or chain applies to its last selector
  alone. The receiver and the selectors before it have no expected type,
  as the receiver of an ordinary member call has none.
- The selector of a safe call `x?.f(a)`, its arguments and its lambdas
  see the place `x` names as non-null (`drive::sched_safe_chain`,
  `drive::assume_expr_non_null`), so `x?.let { x.length }` is clean, and
  `(x as? T)?.let { ... }` narrows `x` to the non-null `T` inside the
  selector. The facts join with the skipped path after the call.
- Each link of a safe-call chain `x?.f(a)?.g(b)` runs only when the
  links before it gave a value, so it also sees every fact in force at
  the end of the link before it: `x` is non-null in `b`, as is `y` after
  a `y!!` in `a`, unless `a` writes them. A link `x?.p` that gave a
  value proves the place `x.p` non-null too. The code after the chain
  keeps the facts common to every path that skips a link. A chain has
  one pending skip continuation and one final join, however long it is.
- A non-null value of a safe call or chain proves what its last selector
  saw at its end (`refinements::non_null_facts`), wherever an operand's
  own place would be proven non-null: `!!`, a throw contract, an Elvis
  with a diverging fallback, a null comparison or an equality that
  proves the operand non-null under the rules above, and an entry of a
  `when` with the call as its subject. A type test, a cast or an `is`
  entry proves it when its type has no null, and also gives the place
  `x.p` of `x?.p` that type. A generic class written without arguments
  in `is`, `as`, `as?` or a `when` type test takes the arguments fixed
  by the operand's type through the class and its supertypes
  (`vlie-inference-type-lookup`, `bare_type.rs`), with star projections
  for the remaining arguments. The shared parameterized ancestor of
  sibling classes can supply the type arguments. This also applies to a
  bare generic source, member or library type alias of a class
  (REQ-2250). A cast with a complete target can constrain a direct
  generic invocation or a safe-call selector that returns its single own
  type parameter and does not use it in a value parameter or extension
  receiver. An explicit instantiation uses its given types. Other cast
  operands are attributed independently of that target. A safe cast
  `v as? T` that gave a value proves what a non-null `v` does, and gives
  the place `v` reads the non-null `T`, so `(x?.p as? T) ?: return`
  narrows `x` and `x.p`. A null value proves nothing about `x`.
- An Elvis `x ?: y` whose left operand completes on a live edge and
  whose fallback diverges (`return`, `throw`, `break`, `continue`, or an
  expression of non-null `Nothing`, such as `error(..)` or a value read)
  restores the facts saved after `x` — discarding writes made only on
  the dead fallback — and proves the place `x` names non-null for what
  follows (`refinements::elvis_non_null_facts`), so
  `x ?: return; x.length` reads a non-null `x`, and `x as? T ?: return`
  or `(x as? T)?.member ?: return` narrows `x` to the non-null `T`. As
  kotlinc does, the Elvis continuation establishes a safe cast's
  receiver fact even when the safe-call selector writes that place. The
  Elvis fork establishes the non-null facts on the path that skips `y`.
  While the fallback itself executes, `x` is known to be `null`
  (`Step::ForkElvis`, `drive::assume_expr_null`), applying any
  `returns(null) implies (...)` contract narrowings recorded on `x`. A
  completing fallback joins with the non-null path. If it also proves
  `x` non-null, that fact survives the join. A Boolean literal fallback
  proves the left operand non-null on the opposite Boolean outcome,
  including when it is a safe call. Writes by the left operand remove
  non-null implication facts about the affected places. An Elvis in an
  already dead context also joins both paths, including fallback writes,
  even when the fallback returns or has type non-null `Nothing`. A
  null-only left operand closes the non-null bypass. When the left
  operand's return type depends on a postponed callback, its bypass
  remains possible during branch attribution. Completing the Elvis with
  non-null `Nothing` ends its normal exit in that case as well.
- A lambda or anonymous function that runs in place joins its normal
  exits with its entry for value facts. The graph records the lexical
  creation point separately from the invocation at the owning call. The
  lambda's own entry determines its normal completion. If its lexical
  entry is dead, `join_invocation_exit` projects the lambda's normal
  exit onto a dead invocation edge before joining, preserving the
  effects of potential writes in the dead continuation. A required
  invocation with no normal exit also ends the normal continuation of
  its call after argument evaluation. Completing the body of an escaping
  Kotlin closure restores the entry facts; the capture scan judges
  stability at later reads of locals that the closure can reassign. A
  call that takes an escaping callback clears facts for its possible
  property writes and reads through reassigned locals after the call,
  even without a calls-in-place contract. A resolved call leaves a
  captured local's own candidate narrowing for the ordered capture
  stability check, which decides whether its stored values invalidate
  that narrowing. An unresolved call also clears the local's facts.
  Smart casts established by a guard, assertion, or throw contract
  inside the body stay local to it, even when `callsInPlace` guarantees
  execution. An in-place write can invalidate a caller's fact. For
  example, `run { x!! }; x.length` still requires a safe call when `x`
  was nullable on entry.
- For a call-argument lambda, `vlie_def::map_kotlin_call_args` maps
  named arguments, `vararg` spans, defaulted parameters, and trailing
  lambdas to parameter slots. Inference intersects unconditional
  `callsInPlace` contracts from `@kotlin.Metadata` and source
  `contract { ... }` blocks (matched only when qualified as
  `kotlin.contracts.contract`, or unqualified inside package
  `kotlin.contracts` or with an unaliased `kotlin.contracts.contract` or
  `kotlin.contracts.*` import) across applicable candidates. When the
  result is `AtLeastOnce`, it clears targets written in the body before
  entry because a later invocation can observe an earlier write. Inside
  a loop, an inline lambda with unknown invocation cardinality also
  clears those targets before entry. An `ExactlyOnce` or `Optional` body
  uses the caller's entry facts. Return contracts (`returns()`,
  `returns(true)`, `returns(false)`, `returns(null)`,
  `returnsNotNull()`) narrow on normal return, boolean conditions
  (requiring a non-null `Boolean` subject before failing a `when`
  `true`/`false` arm implies the opposite polarity), null comparisons,
  Elvis fallbacks, safe calls, `!!`, and `is` type tests whose tested
  type semantically excludes `null` (`Expr::TypeCheck` and
  `Pat::TypeTest`).
- Every lambda or anonymous function tracks local `return` exits
  targeting that callable itself (explicit `label@` via
  `Expr::Lambda::label`, implicit call-site `return@call` via
  `BodySourceMap::unresolved_jump_labels` when no explicit label
  suppresses it, and unlabeled `return` inside `fun() { ... }`),
  clearing targets written in any enclosing `finally` block and joining
  each surviving local-return edge with the body's non-diverging tail
  exit. A non-completing `finally` cancels a protected local-return
  exit. Non-local returns to the enclosing function diverge past the
  call (`REQ-2256`). A deferred Case C lambda reserves its entry point
  with the facts active at its definition site during Phase 1, so Phase
  2 evaluates it against those facts rather than guards written later in
  the enclosing body. Attribution attaches its normal exit to the graph
  after solving the body. `lambda_outcomes` supplies that flow decision
  to the typed stage and diagnostic builder.
- A Kotlin lambda's or anonymous function's effective result type is the
  least upper bound of its normal completion type (omitted when the body
  diverges with non-null `Never`) and the value type of each local
  `return` targeting it (`Unit` for a bare `return`, a numeric literal
  at its default type). A lambda literal or expression-bodied `fun`
  completes with its tail value; a block-bodied `fun` (a `KT_BLOCK`
  body) completes with `Unit`, so its last statement has no result
  target and does not participate in deferred result inference. Local
  returns never unify with the enclosing function's return type. A
  lambda whose body has the bottom result retains that result as
  inference evidence; its function descriptor receives its proper
  contextual result once the enclosing call finishes or a declared
  target supplies it. Without a contextual result, the lambda's
  descriptor retains the bottom result.
- Each match arm contributes to a common exit. The unmatched path
  contributes only when structural labels and typed subject coverage do
  not prove exhaustiveness. A write in one arm does not affect a
  mutually exclusive sibling. A failed pattern condition, a failed
  guard, or a Java case that falls through can change what the next arm
  reads. An empty match completes with `Unit`.
- `begin_try` associates the statement's structural owner with pending
  exceptional flow nodes. The graph attributes the catch dispatch point
  before following a catch continuation. A `try` builds its normal
  continuation from the `try` body's normal exit (omitted when the body
  diverges with non-null `Never`) joined with each non-diverging `catch`
  exit. Entry facts minus targets written in the `try` body seed every
  `catch` clause and the exceptional entry into `finally`; targets
  written in any `catch` body are also cleared from `finally`'s
  exceptional entry without clearing facts on the normal continuation.
  When a `finally` block is present, it runs against the intersection of
  the reachable normal continuation and the exceptional entry, and its
  own writes and facts update the normal continuation (or leave the
  `try` diverging when `finally` diverges).
- A loop prepass uses a worklist to collect written targets, including
  writes in nested expressions. Java collects written local bindings,
  including increment, decrement, and augmented assignment targets.
  Kotlin's repeatable-scope scan follows FIR's effectively local
  variable assignment analysis and clears only those bindings at entry
  (`REQ-2253`, `REQ-8458`). Mutable property reads before an actual
  write retain the candidate guard and its stability requirement. Kotlin
  loop exit facts intersect the graph nodes at reachable breaks
  targeting that loop. A `while` or `for` tests before its body and may
  execute zero times. A `do`-`while` tests after its body; normal body
  completion and continues targeting the loop join before that test.
  Jumps across call-argument lambda literals contribute only when every
  crossed argument resolves to an inline parameter without `noinline` or
  `crossinline` and the non-local jump feature is enabled. The walk
  retains pending graph edges until the enclosing calls resolve. Direct
  lambda arguments are registered before postponed-atom attribution, and
  a suspended call's reachability check runs after its atoms resume. The
  loop's conditional break participates in the exit join unless its
  condition is literal true. An expression of non-null `Nothing` leaves
  no continuing path. A jump across a `finally` drops facts invalidated
  by its writes, gains facts established by its normal completion, and
  has no exit when the `finally` diverges. Java loop exit restores the
  cleared entry. Kotlin loop entry clears local bindings with ordinary
  assignments in the repeatable region. FIR's assignment prepass
  excludes increment, decrement, and augmented assignments (KT-57563).
  Property and operator writes still transfer facts at execution.
- A loop has type `Unit` if a break can target it and non-null `Never`
  otherwise. Unlabeled breaks target the innermost loop or Java switch
  statement. Labeled breaks use HIR label identity. The Kotlin walk
  admits breaks across the resolved inline-transparent lambda boundaries
  above; opaque lambdas, local functions, and separate class bodies do
  not contribute exits. A synthetic exit for a literal-true loop
  condition has a dead incoming edge. When both incoming nodes are
  unreachable the join intersects their facts and remains unreachable.

| Pattern                                      | Continuation                                                                                                                        |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `if (x == null) return; use(x)`              | The return leaves only the non-null path.                                                                                           |
| `if (a == null \|\| b == null) return`       | Both operands are non-null.                                                                                                         |
| `x!!; x.length`                              | The assertion establishes non-nullness for the read.                                                                                |
| `if (x is T) use(x) else ...`                | The else branch records the exclusion of `T`.                                                                                       |
| `if (x == null) null else 1`                 | The null branch completes, so `x` remains nullable.                                                                                 |
| `checkNotNull(x)` or `requireNotNull(x)`     | Normal completion narrows `x` to non-null through the stdlib `returns() implies (value != null)` contract (`REQ-2257`).             |
| `require(cond)` or `check(cond)`             | Normal completion applies the positive narrowings of `cond` through the stdlib `returns() implies value` contract (`REQ-2257`).     |
| `if (!s.isNullOrEmpty()) s.length`           | The `false` return branch narrows `s` to non-null through the stdlib `returns(false) implies (this != null)` contract (`REQ-2257`). |
| `returns(...) implies (...)` (source or JAR) | Narrows receiver or mapped argument targets on normal return, `true`, `false`, `null`, or non-null result (`REQ-2257`).             |

Every form of Kotlin smart cast the walk supports, each of which narrows
a local, the implicit `it`, a stable member property named bare or
through `this`, or a stable qualified path:

| Form                             | Example                                                                                                           | Where the smart cast holds                                                           |
| -------------------------------- | ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Type test                        | `if (p is Sub) p.only()`                                                                                          | The branch where the test holds; `!is` swaps the branches.                           |
| Null check                       | `if (x != null) x.length`                                                                                         | The branch where `x` isn't null.                                                     |
| Non-null equality                | `if (x?.name == name) x.name.length`                                                                              | The branch where they are equal.                                                     |
| `&&`, `\|\|` and `!`             | `if (x == null \|\| x.isEmpty()) return`                                                                          | The right operand and the combined outcome.                                          |
| Divergent branch                 | `if (x == null) return; x.length`                                                                                 | The code after the `if`.                                                             |
| `when` with a subject            | `when (x) { null -> 0; is String -> x.length }`                                                                   | Each branch, and the branches after a failed condition.                              |
| Subjectless `when`               | `when { x !is String -> 0; else -> x.length }`                                                                    | Each branch and the code after branches that all leave.                              |
| Assertion and return contract    | `x!!`, `checkNotNull(x)`, `require(x is T)`, `!s.isNullOrEmpty()`, user `contract { returns(...) implies (...) }` | After the call or on the matching result branch (`true`, `false`, `null`, non-null). |
| Cast                             | `p as Sub; p.only()`                                                                                              | The code after the cast.                                                             |
| Safe cast with a non-null result | `if ((p as? Sub)?.member == null) return; p.only()`                                                               | The outcome that proves the safe cast succeeded.                                     |
| Elvis with a divergent fallback  | `x ?: return; x.length`                                                                                           | The code after the Elvis.                                                            |
| Safe call                        | `x?.let { x.length }`                                                                                             | The selector, its arguments and its lambdas.                                         |
| Safe-call chain                  | `x?.trim()?.get(x.length)`                                                                                        | Every later link.                                                                    |
| Non-null safe-call value         | `if (x?.trim() != null) x.length`                                                                                 | Wherever the value is proven non-null.                                               |
| Assignment                       | `x = "a"; x.length`                                                                                               | The code after the write, for a local no closure reassigns.                          |
| Qualified path                   | `if (o.inner.text != null) o.inner.text.length`                                                                   | Wherever a fact on the same stable chain holds.                                      |
| Stored condition `val`           | `val ok = x != null; if (ok) x.length`                                                                            | Where the `val` holds while no implicated target is written.                         |
| Stored safe-call/cast `val`      | `val n = x?.name; if (!n.isNullOrEmpty()) x.use()`                                                                | Wherever the `val` is proven non-null while no implicated target is written.         |
| Captured value in a class        | `if (x != null) object { val n = x.length }`                                                                      | The members of a class the body declares after the check.                            |

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
