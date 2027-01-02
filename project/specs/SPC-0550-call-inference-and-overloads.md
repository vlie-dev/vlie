---
id: SPC-0550
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-7341,
    REQ-5700,
    REQ-5770,
    REQ-5776,
    REQ-5716,
    REQ-2300,
    REQ-2301,
    REQ-2302,
    REQ-2304,
    REQ-2310,
    REQ-2311,
    REQ-2312,
    REQ-2313,
    REQ-2320,
    REQ-2321,
    REQ-2322,
    REQ-2323,
    REQ-2324,
    REQ-2330,
    REQ-2331,
    REQ-2332,
    REQ-2333,
    REQ-2334,
    REQ-2340,
    REQ-2341,
    REQ-2342,
    REQ-2344,
    REQ-2345,
    REQ-2346,
    REQ-2350,
    REQ-2351,
    REQ-2352,
    REQ-7911,
    REQ-8380,
    REQ-8403,
    REQ-8488,
    REQ-8489,
    REQ-8550,
    REQ-8552,
    REQ-8553,
    REQ-6961,
  ]
---

# Call inference, member lookup, and overload resolution

## Status

| Field                    | Value                                                                                                                                                                                                                                                                                                                       |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                    | Partially implemented                                                                                                                                                                                                                                                                                                       |
| Owning crate and modules | `vlie-inference-bodies`, `vlie-inference-expressions`, `vlie-inference-call-completion`, `vlie-inference-call-selection`, `vlie-inference-candidate-preparation`, `vlie-inference-candidate-mapping`, `vlie-inference-expression-disambiguation`, `vlie-inference-overload-applicability`, `vlie-inference-receiver-lookup` |
| Parent specification     | `SPC-0540` (type inference of function bodies)                                                                                                                                                                                                                                                                              |
| Related specifications   | `SPC-0570` (constraint inference engine), `SPC-0580` (applicability, capture, and target typing), `SPC-0560` (Kotlin inference and smart casts)                                                                                                                                                                             |

Java call inference, JLS §15.12.2 phased overload selection, Kotlin
scope-level overload selection, uniform invocation signatures across
source, bytecode, and Kotlin JVM-projected declarations, JLS §18.5.2
check-phase dependency ordering (`java_invocation_completion.rs`),
generic varargs binding, independent class/method type-parameter
solving, constructor overload resolution, source and bytecode diamond
inference (including anonymous diamonds and generic constructors),
method references, inherited member and field lookup, and Kotlin
postponed-atom completion are implemented.

## Scope

This specification defines how the body walk types method calls,
constructor and diamond creations, field/property accesses, and method
references: receiver-aware and inherited member lookup, unified
`Candidate` construction, Java vs. Kotlin argument scheduling,
language-specific overload selection, varargs handling, lambda shape
narrowing, and diamond inference.

It is a child of `SPC-0540`. Constraint reduction, incorporation, and
JLS §18.4 resolution rules live in `SPC-0570` and `SPC-0580`; Kotlin
smart casts and Kotlin-specific language features live in `SPC-0560`.

## Boundary

- **`walk/candidate.rs`**: Builds one uniform `Candidate<'db>` per
  potentially applicable method, constructor, or top-level function from
  `DeclProvider` / `declarations_in` — covering Java source, bytecode
  stubs, local/anonymous classes, and Kotlin source declarations via
  `vlie_def::jvm_projection`.
- **`vlie-inference-call-completion`**: Owns candidate target
  instantiation, Kotlin bare-call and extension applicability, receiver
  and function-value dispatch, implicit-parameter candidates, branch and
  call result completion, and Java invocation and lambda check-phase
  attribution. `java_invocation_completion.rs` drives JLS §18.5.2.2
  dependency ordering (`attribute_in_order`) and generic invocation
  solving (`infer_generic_invocation`). Java invocation scheduling
  (`schedule_call`) is in `vlie-inference-receiver-lookup`
  (`java_invocation_parts.rs`), and argument leaf splitting
  (`Arguments::of`) is in `vlie-inference-candidate-mapping`
  (`java_argument_mapping.rs`).
- **`walk/call.rs`**: Implements `infer_call_combine`, receiver and
  supertype method lookup (`lookup_method_in_type`, `SelectionLookup`,
  `type_through_receiver`), constructor diagnosis
  (`diagnose_constructor_call`), diamond candidate construction and
  solving (`diamond_constructor_candidates`, `solve_diamond`).
- **`walk/java_property.rs`**: Finds the property Kotlin makes of a Java
  getter (`find`), types its read as a call of the getter (`read`),
  records a call of its value (`call_value`), and pairs the getter with
  its setter (`JavaProperty::setter`). Getters come from every Java
  class in the receiver's supertype closure and every ancestor reachable
  through a Java class in that closure (so accessible Kotlin
  `fun getX()` methods inherited by a Java subclass expose synthetic
  properties, excluding Kotlin JVM property parts, compiler-synthesized
  methods, and inaccessible members). `JavaProperty` keeps the selected
  getter's candidate, and its type, its resolution, the setter paired
  with it and the implicit-return edge of a Kotlin override (`SPC-1610`)
  all come from that one candidate. A getter the code can access comes
  before a hidden one of the same property.
- **`function_value_dispatch.rs` in call completion**: Types a Kotlin
  call of a value. A value takes part in a call only when an `invoke` of
  it, its own or an extension, takes the arguments. Otherwise the
  functions of its name are asked, those of an implicit receiver
  included. Scheduling a call and selection both require the `invoke` to
  be accessible and its parameters to take the lambdas' shapes and the
  types of the arguments typed so far. When no function of the name
  takes the arguments' shape either, the value stays the callee that the
  call is judged against. In a bare call the property of a receiver's
  Java getter whose value is a function, or has an `invoke` that takes
  the arguments, comes before a function declared further out than the
  receiver. A value that needs a top-level extension `invoke` comes
  after every function that takes the arguments. One whose extension
  `invoke` an implicit receiver or a local scope declares is asked with
  the value. For a member property of a function literal's implicit
  receiver, the callback lookup and invocation selection likewise defer
  a top-level extension `invoke` until the ordinary callable levels have
  no applicable candidate. A member extension property can supply a
  callable value when its dispatch receiver is implicit, including a
  function literal's receiver. The property lookup follows the
  dispatch-receiver tower and checks the explicit or implicit extension
  receiver and invocation applicability before accepting a level. The
  dispatch receiver's class arguments, projected through inheritance,
  substitute both types. A property whose value has an applicable member
  `invoke` or function type precedes a function at a farther dispatch
  level. Applicable local or captured extension callables precede member
  extension properties. A property whose receiver or invocation does not
  apply leaves later levels open. In a call through a written receiver,
  an implicit receiver's member property of a non-null function type
  with a receiver competes at that receiver's level when the body can
  access it, its receiver type, type arguments included, takes the
  written receiver (a receiver that may hold null, a type variable whose
  bounds allow it included, only if the receiver type allows null), and
  its parameters take the arguments. Local declarations and the member
  extensions of that receiver or a nearer one come before it, and it
  comes before every declaration farther out, including an applicable
  top-level extension. A call with a lambda argument chooses the
  property before the lambda is typed, a member or an extension
  property, by the shape of the arguments and the types already known,
  against extensions that pass the same tests, so the chosen parameter
  types type the lambda. Where other declarations compete, an extension
  property with a nullable dispatch receiver or value type is no
  candidate, and none recovers a nullable written receiver. When
  reporting a receiver miss (`receiver_miss`), the call gathers failed
  receiver-function values from lexical scopes, implicit receivers, and
  outer declarations. Invocations of the same arity and suspension kind
  retain the last occurrence of their `invoke` declaration; different
  invoke signatures count as distinct candidates. A unique
  wrong-receiver candidate gives the failed call its result type. For a
  member extension reached through different implicit receivers, the
  last sighting of the declaration supplies the dispatch type arguments.
  Explicit method type arguments can substitute its own variables, while
  uninferred variables remain unknown. No candidate result is invented
  for an unresolved or ambiguous call.
- **`walk/overload.rs`**: Implements Java phased applicability
  (`applicable_by_phase`, `select_best_candidate`), JLS §15.12.2.5
  specificity (`more_specific`, `most_specific`),
  lambda/method-reference shape filtering (`functional_shape`,
  `lambda_shapes_match`), `search_is_ambiguous`, and call diagnostics
  (`diagnose_call_application`). `walk/overload/selection.rs` holds
  `CallSelection`, the one selection of a call site, and what an
  unresolved argument leaves of it.
- **Kotlin selection and completion**: `vlie-inference-call-selection`
  selects candidates within each scope level and reports Kotlin
  call-application diagnostics; `vlie-inference-candidate-preparation`
  and `vlie-inference-candidate-mapping` prepare their mapped arguments.
  `kotlin_call_postponed.rs` drives Kotlin call scheduling
  (`schedule_call`) and postponed-atom completion
  (`complete_kotlin_call`). Its private callee resolver in
  `kotlin_call_callee.rs` decides whether a call passes its arguments to
  a function or a value. The scheduler aligns one expected entry with
  each argument position, using `Expected::Unknown` for a missing
  target. Its unfinished callback positions index this aligned list.
- **`walk/callable_ref.rs` and `walk/callable_ref/`**: Resolve Kotlin
  callable references (`::f`, `x::f`, `T::f`, properties, extensions,
  and constructors) as postponed atoms against expected function,
  reflective (`KFunctionN`, `KSuspendFunctionN`, `KProperty*`), and
  Kotlin SAM types, and probe candidate applicability and adaptation for
  `KotlinSelection`. Callable references and ordinary calls share
  `signature_types_at_least_as_specific` for signature-type comparison,
  including the declared extension receivers and the other candidate's
  generic bounds (REQ-2443). Callable-reference target matching holds
  the enclosing declaration's type parameters rigid for receiver, input,
  result, and reflective-type checks, including final argument retyping.
  The referenced generic declaration's own variables remain available to
  its solver. Both use the same receiver lookup for source, class-file,
  local and captured declarations. The reference's function type retains
  the qualifier's receiver type for unbound references. A complete
  candidate collection with no callable reports `K06004` at the
  referenced name; incomplete and speculative collections do not report
  absence. A receiver must be a resolved applied type (or an array with
  a resolved applied class view) with fully resolved supertypes before
  qualified member collection is complete. The unqualified receiver
  tower requires every implicit receiver to be a resolved applied type
  with fully resolved supertypes.
- **Method references**: `method_reference_attribution.rs` in callback
  attribution implements `infer_method_ref_combine`;
  `callable_reference_signatures.rs` in overload applicability
  implements `ReferenceSite`, `exact_method`, and `exact_constructor`.
  Receiver lookup (`callback_signatures.rs`) extracts SAM signatures.
  Call completion (`invocation_and_lambda_attribution.rs`) owns Kotlin
  call-signature pre-resolution (`resolve_call_targets`,
  `positions_candidates_disagree_on`).
- **`walk/resolve.rs`**: Implements `resolve_new_expr_type`,
  `infer_field_access`, `lookup_field_in_type`, and JLS §6.5.5 lexical
  nested-type lookup (`resolve_nested_in_lexical_scope`).

All HIR- and syntax-shaped call preparation—candidate lookup,
argument-to-parameter pairing, Kotlin trailing-lambda alignment,
extension receiver checks, diamond candidates, deferred-lambda
scheduling, and method-reference shaping—stays in
`crates/infer/vlie-inference-bodies/src/` before entering
`walk/solve.rs` and `crates/infer/vlie-inference-constraints/src/`.
Shaping is not pushed into `InferencePolicy` because policies govern
bound reduction, scheduling, and resolution without viewing HIR, keeping
`infer/` free of syntax-shaped cases. Method references are not
desugared to lambdas because a reference names a declaration whose own
parameters and unbound-receiver arity shift drive `REQ-2310` and
`REQ-2311`. Cost: call shaping stays large across
`walk/{call,java_call,func}.rs` and debugging a call spans both the walk
and the solver.

## Behaviour

### Invocation signature model (`walk/candidate.rs`)

Every method, constructor, or top-level function considered by
invocation inference has a `Candidate<'db>` signature:

- Stores `name: ResolvedName`, `method_name`,
  `type_params: Option<OwnTypeParams>`, `params`, `result`, `varargs`,
  `polymorphic_signature`, `throws`, `thrown`, `accessible`,
  `is_abstract`, `cls_subst`, `kotlin_mapping`, `type_arg_fit`,
  `dispatch`, `called_on`, and `extended`.
- Raw receivers erase `type_params`, `params`, `result`, and `thrown`
  per JLS §4.8.
- Class-level type parameters (`cls_subst`, capture-converted on Java
  receivers via `java_captured_type_args`) are substituted separately
  from the method's own type parameters (`OwnTypeParams.owner` =
  `vlie_def::method_type_param_owner`, distinct from the declaring
  class's `TypeId`), so class-level and method-level type parameters at
  the same index (such as `Optional<T>` and `orElseThrow<X>`) never
  collide (REQ-8553).
- Generic type parameters in method parameter and return `TypeRef`s
  resolve to `TypeKind::TypeParam { owner, index }` placeholders via
  `resolve_type_ref_with_type_params`.

### Java vs. Kotlin call scheduling

#### Java invocations (`java_invocation_completion.rs`)

Java calls follow JLS §15.12.2 and §18.5:

1. `java_invocation_parts::schedule_call` evaluates the outer instance
   (if any), receiver, and every argument with no expected type — no
   target is guessed from candidates before selection. Standalone
   expressions get their types; explicitly typed lambdas are attributed
   with their declared parameters; nested generic invocations and
   diamonds keep their `NestedCall` contexts open; implicitly typed
   lambdas and inexact method references wait.
2. Overload selection (`overload::CallSelection`) runs JLS §15.12.2
   phases — strict, loose (with boxing/unboxing), and variable-arity —
   and selects the unique most-specific candidate (JLS §15.12.2.5,
   REQ-8380). When no overload applies, inference takes a recovery
   candidate through `CallSelection::typed_candidate` alongside precise
   `J11001`–`J11004` diagnostics (REQ-8403) rather than scoring
   candidates by parameter-match closeness.
3. For generic invocations, `Arguments::of` pairs each argument
   (splitting poly conditional and switch results via `split_leaves`)
   with its formal parameter (expanding varargs via `formal_at`), and
   `attribute_in_order` runs the JLS §18.5.2.2 check phase — attributing
   waiting lambdas and inexact method references in input/output
   dependency order (breaking cycles by first waiting argument), joining
   `NestedCall`, `JoinedLambda`, and generic `MethodRef` contexts into
   `solve::solve_joint`.
4. For non-generic invocations, invocations with explicit method type
   arguments, and constructors, `vlie-inference-expressions`
   (`invocation_attribution.rs::check_selected_arguments`) invokes the
   unified check phase in `java_invocation_completion.rs`
   (`check_against_formal` / `finish_lambda`, alongside
   `attribute_in_order`), attributing waiting Java lambda arguments —
   including overloaded calls and variable-arity tail arguments — once
   against the chosen method or constructor's instantiated parameter
   type (REQ-5700), setting parameter types and target return type and
   recording the functional-interface type. Explicit method type
   arguments substitute into the formal parameters before lambda
   attribution. For ordinary arguments, the check phase records
   unchecked conversion against the instantiated formal parameter,
   including when the invocation is nested. A standalone lambda already
   attributed before selection retains the selected SAM descriptor and
   its expected body result in opt-in type records even when mismatched
   arity rejects conversion. Rejected arity does not install semantic
   lambda targets or SAM conversions.

For Java and Kotlin method and constructor calls with no applicable or
uniquely most specific overload, selection retains the same-name
declaration candidates as owned IDs in the inference result for
navigation (SPC-0280). Java constructor creations, diamond creations,
Java delegations, and Kotlin source delegations use their constructor
selection. Kotlin method calls collect rejected receiver members and
further visible callable layers after selection fails. Recovery typing
uses the selected recovery candidate.

#### Kotlin calls (`kotlin_call_postponed.rs`)

Kotlin calls use candidate-owned postponed atoms and joint constraint
completion. `vlie-inference-candidate-preparation`
(`kotlin_call_mapping.rs`) runs `vlie_item_tree::map_kotlin_arguments`
for pre-typing expected-type propagation
(`apply_expected_argument_mapping`), `KotlinCandidate` applicability
(`map_candidate_arguments`), and check-phase typing — covering named
arguments, Kotlin 1.4+ mixed positional-named arguments, defaulted
parameters (including non-trailing defaults, defaults inherited from
overridden source or bytecode declarations via
`effective_kotlin_parameters`, and named arguments after a default),
`vararg` parameters (including non-trailing `vararg` and `*spread`,
checking spread compatibility against `kotlin_view::vararg_parameter`),
trailing lambdas outside `(...)`, local functions (which route through
`Callee::Function` rather than positional `Callee::Value`, and validate
via `KotlinSelection`), function-type `invoke` (which selects built-in
`invoke` forms through `KotlinSelection` and falls back to the extension
`invoke` candidates that take the function value when the built-in forms
do not apply; recovery prefers a candidate whose arguments map over a
mapping failure, searching the extension scope levels for such a
candidate, with the built-in forms preferred at equal rank), operator
convention calls (`operator_selection` consumes `map_arguments`'s
boolean outcome), and rejection of named arguments to Java source and
bytecode callees (`K11006`). A candidate whose mapping fails is
inapplicable; the selected candidate passes its mapped call-site-ordered
formal types once to the check phase:

1. Evaluate the receiver standalone, with no expected type.
2. Pre-resolve per-argument expected types via `resolve_call_targets`
   and compute candidate disagreements via
   `positions_candidates_disagree_on`, both drawing from the same
   argument-mapped candidate collector (`call_candidates` /
   `receiver_member_candidates` / `extension_callback_candidates`,
   walking supertypes with override deduplication for inherited members
   across source and bytecode metadata, REQ-2301, REQ-5776, and mapping
   each Kotlin candidate's formals into call-site argument order via
   `apply_expected_argument_mapping`, giving array expected types to
   named or `*spread` `vararg` arguments and propagating expected types
   to named arguments after omitted defaults and trailing lambdas).
   Every receiver of a known type collects them: its members are those
   of its member classes (its own class, a type parameter's bounds or an
   intersection's parts), and extensions are matched against the
   receiver type itself, so a type-parameter or function-type receiver
   gives a lambda its parameter types as a class does. Inheritance
   applies across all member classes at once: a method two of them
   inherit is one candidate, a method overrides one of equal erasure in
   a supertype of its class, and methods of unrelated classes are one
   candidate only when their type parameter bounds and parameter types
   are the same. When the same signature is declared by unrelated
   bounds, an accessible declaration represents that signature ahead of
   one whose visibility hides it. A Kotlin call through a type parameter
   or an intersection selects once among those members. A call of a
   value that has no function type, whatever its other known type, takes
   its expected types from the `invoke` operators of that type. An
   unknown or unsolved receiver or value collects none.
   Package-qualified Kotlin calls use the source and binary top-level
   functions of the named package together with its same-name class
   constructors. When neither has a candidate applicable to the argument
   shapes and known argument types, callback attribution considers the
   classifier's functional-interface constructor or its object or
   companion `invoke`, including applicable extensions. The package
   supplies no value receiver, so a same-name extension-function value
   in scope cannot supply the callback target. Candidates are filtered
   by `explicit_type_arg_count_fits` inside
   `apply_expected_argument_mapping` (for Kotlin calls with explicit
   type arguments, keeping only non-constructor candidates that declare
   that many type parameters before selecting a receiver or scope level
   so wrong-count candidates neither block later tower levels nor
   introduce spurious callback disagreements), `potentially_applicable`
   (excluding non-functional primitive, array, and non-`Any`/`Object`
   class parameters per REQ-5770, Kotlin interfaces declared without
   `fun`, and interfaces whose complete hierarchy declares zero or more
   than one abstract method, so `value { v -> v.length }` beside
   `value(handler: Handler)` takes `value(handler: (String) -> Int)`;
   Kotlin reflective callable interfaces such as `KFunctionN` and
   `KPropertyN` remain potentially applicable for callable-reference
   arguments while rejecting lambdas) and `usable_for_lambdas`.
   Disagreement detection compares projected argument-order parameter
   types at each supplied argument (including in its recovery fallback
   when `potentially_applicable` leaves no candidate), matching each
   candidate's own type parameters by index and treating two function
   types whose receiver and parameter types agree as agreeing when both
   return a bare own type parameter. At a Kotlin lambda argument with a
   functional target, a competing parameter with a known non-functional
   descriptor (such as `Any` or the element type of Java `Object...`)
   supplies no callback inputs and is omitted from the disagreement
   comparison. Unknown parameter types and competing functional targets
   remain in the comparison. For calls passing a lambda or callable
   reference, `usable_for_lambdas` skips any candidate whose callback
   function, reflective callable, or SAM parameter types contain `Error`
   (the return position is exempt because callee type parameters there
   solve from the callback body or referenced callable); if no candidate
   is usable, `None` is returned so no broken target is pushed into a
   callback. Receiver calls falling through to extensions walk scopes
   outward via `extensions_in_scope_matching` until a scope has at least
   one mapped, potentially applicable extension candidate (matching
   already-typed plain arguments when any scope does) for expected types
   and disagreements (`extension_callback_candidates`), and bare calls
   apply the same known-argument narrowing when walking scopes in
   `bare_call_applicability::candidates_by_shape`. A generic class or
   function formal still has a fixed outer type before its arguments are
   inferred. For a typed plain Kotlin argument with a resolved
   hierarchy, `candidate_fits_known_args` compares that erased shape
   before applying declaration priority. A concrete `Sequence` seed
   rules out the ordinary function-seed overload of `generateSequence`;
   its low-priority value-seed overload then supplies the callback input
   type. An inapplicable explicitly imported extension does not hide a
   star- or default-imported one on either an explicit or an implicit
   receiver. A layer's candidates are its functions and function values,
   and the member `invoke` operators of the class of a value
   (`bare_call_priority::mapped_candidates_by_shape`) that the body can
   access. A value of an extension function type takes its receiver from
   the implicit receivers or as its first argument
   (`bare_candidate_mapping::function_value_forms`). A function comes
   before the call of a value in the same layer, a value that doesn't
   take the arguments hides nothing further out, and a function
   literal's receiver offers its accessible member functions before its
   accessible properties
   (`bare_call_applicability::property_candidates`). The property of a
   function literal's receiver supplies extension `invoke` callback
   targets by the same applicability walk as other extension calls, with
   the arguments already typed and the property's type as the receiver.
   A member the body can't access comes after every accessible member,
   property and extension. It is no candidate of the call
   (`CallCandidates::Inaccessible`) and gives its parameter types only
   to the arguments of a call that nothing else takes. When a Kotlin
   call's candidates expect different types of a lambda and every other
   argument is typed, Kotlin selection runs over them before the lambda
   is typed (`narrow_by_selection`): a unique winner alone gives the
   expected types, so in `take({ x -> .. })` a function type parameter
   types `x`, beside a `vararg` of a `fun interface`. Without one the
   candidates stay in disagreement. When extension candidates disagree
   on a lambda parameter type, selection retains their common function
   receiver, parameter types, and suspension status after receiver and
   plain-argument inference (`extension_expected_from_overloads`) if
   every candidate gives the same known inputs. The lambda infers its
   body without a candidate-specific return target, so the resulting
   function type informs applicability, as in the result-type overloads
   of `sumOf`.
3. The mapped `KotlinCandidate` queues lambda and callable-reference
   arguments as postponed atoms. Ordinary arguments are evaluated in
   lexical order (REQ-2352). A bound callable reference evaluates its
   receiver expression standalone with no expected type. An unresolved
   generic invocation in argument position retains its `NestedCall`
   problem, including the bounds from already attributed lambdas, to
   join the candidate's constraint system. Suspension is limited to
   direct arguments of calls that resume postponed atoms; constructor
   and anonymous object creation arguments finish attribution
   immediately.
4. Partially solve the candidate's constraints from its receiver,
   expected result, ordinary arguments, joined nested calls, and
   attributed atoms. Attribute the first postponed atom with usable
   input types—reading expected inputs from Kotlin function types,
   reflective callable types (`KFunctionN`, `KSuspendFunctionN`,
   `KProperty*`), SAM interfaces, and shared `CallbackInputs`—including
   the receiver and implicit parameter through the shared lambda scope
   binding. The receiver and parameters whose types are inferred must be
   free of unresolved inference variables. Explicitly typed lambda
   parameters are ready from their annotations. Anonymous functions also
   declare context parameter types, which precede their written value
   parameters in the callback signature and are ready from their own
   declarations. If none has usable inputs, recover in source order.
   Repeat the partial solve after every atom so a sibling argument,
   lambda result, or callable reference can inform the next atom
   (REQ-2350, REQ-2351).
5. Complete the selected candidate using `solve_joint` with the Kotlin
   policy. During `KotlinSelection`
   (`walk/kotlin_call/applicability.rs`), each candidate probes concrete
   and generic callable-reference parameters directly against
   `callable_ref` (checking reflective family, mutability, variance, and
   adaptation) and includes generic extension-receiver constraints in
   applicability solving even when the value parameters do not constrain
   the declaration's type parameters. A standalone callable reference
   supplies its reflective class to receiver lookup and constraint
   solving, including through an inferred local or property. On generic
   calls, callable-reference arguments whose formal parameter mentions
   the callee's type parameters are deferred until receiver and
   non-reference argument constraints partially solve those type
   parameters; partially solved types are substituted only into
   callable-reference input positions (leaving output/return type
   parameters open so return constraints still participate in the joint
   solve). For a bare shared method type parameter whose inferred
   callable type comes from a sibling's lower bound, a later reference
   also uses the callable's input-only target while its result can widen
   the final type. Written explicit type arguments, contextual return
   constraints, informative declared upper bounds and invariant compound
   constraints retain their complete target evidence. A partially
   unresolved callable target does not establish a definitive overload
   ambiguity merely because its incompatible input/result constraints
   are still open. A contextual nullable `Unit` upper bound on the
   result of the left operand of Elvis reaches its nested callable
   result even while the callable's input variables remain open. The
   bound is an expected result, not a non-null `Unit` coercion or a
   final type fixation. `object` or companion object qualifiers in
   `Obj::member` are bound to their singleton instances. Literal
   argument inference reads the callable inputs of both function and
   reflective reference types. Generic applicability and completion
   share the type evidence of a successful target match, including an
   adapted signature before literal arguments are constrained.
   Applicable candidates that accept callable references without
   adaptation take priority over candidates requiring callable-reference
   adaptation (omitted defaults, `vararg` expansion, `Unit` coercion, or
   `suspend` conversion) before specificity comparison. Before that,
   applicable declarations annotated
   `kotlin.internal.LowPriorityInOverloadResolution`, in source or in a
   class file, give way to every other applicable one, in their own
   scope level or in a farther one: a member to an extension, a member
   of an implicit receiver to one of an outer receiver or to a top-level
   function, a near extension or bare name to a farther one. The search
   for the parameters of a callback argument passes them over in the
   same way. They are chosen only where no other applies. Callable
   references share signature-type specificity solving with calls,
   including a declaration's extension receiver. After selection chooses
   a winner (both non-generic calls and completed
   `resolve_generic_method` invocations), callable-reference arguments
   targeted by reflection or SAM types, missing a member resolution, or
   not yet assignable to the winning formal finalize against the winning
   parameter type so their recorded type, reflection metadata, and
   member resolution match the chosen overload. A compatible reflective
   reference can retain its class when passed to a function-type target.
   A nested invocation in a lambda's result position contributes its own
   return constraint. While it is incomplete, the lambda's type records
   no binding for the enclosing call's variables, so `run { Box(1) }`
   completes as a `Box<Int>`. A SAM-converted argument contributes its
   original result expressions against the SAM signature, preserving
   their type evidence through provisional target substitution. Record
   the nested invocations' solved type arguments and result types from
   the completed system. A nested call's uninformed variables remain
   eligible for inference until completion. Independently supported
   common-type fixations propagate through compound constraints to all
   nested variables they determine, without using uninformed defaults as
   evidence.

The callback and mapped-member paths use the same Kotlin argument
mapping as selection and inference. Kotlin receiver class projection
(`walk/receiver_bounds.rs::receiver_bound_classes`) supplies both member
lookup and extension applicability. It exhaustively traverses reachable
type-parameter, intersection, captured, flexible, and Java-projected
array/primitive/unit types using visited-type and visited-variable cycle
guards without a depth cutoff. A flexible receiver supplies the classes
of its lower bound, a capture those of its upper bound, and a function
type its parameterized `FunctionN` or `SuspendFunctionN` class.
`ReceiverBounds::Open` marks `Nothing`, inference variables, integer
literals, and types without a resolved class projection.
`ReceiverBounds::Unresolved` marks an `Error` or an unresolved
type-parameter owner. Both retain known class bounds, and an unresolved
bound takes precedence over an open bound regardless of traversal order.
`receivers::member_classes` reads the retained classes for member
selection, property lookup and callback input inference. One receiver
contributes the members of all its classes to the same selection
(`kotlin_receiver_completion::type_receiver_call_among`), with each
candidate carrying its receiver class and substituted type arguments.
This holds for written and implicit receivers, including function
literals. Declared extension applicability
(`extension_applicability::takes_receiver` and
`bare_call_receiver_selection::fits_receiver`) checks both receiver
class membership and receiver type arguments against the resolved
upper-bound classes, including expanded aliases and function signatures,
leaving `Open` and `Unresolved` receivers unrestricted for recovery.
Local extension and receiver-function-value applicability uses the same
class projection and the resolved receiver arguments. A Java platform
receiver can call an applicable member; an explicitly nullable receiver
needs an extension that accepts it. Non-extension methods of class-file
and synthetic class declarations are classified as non-extension library
functions rather than callable values, so inherited bytecode members
such as `Object.toString` or `Any.toString` do not shadow outer
extensions such as `Any?.toString` during receiver-qualified extension
lookup. On a nullable Kotlin receiver outside a safe call (`?.`),
ordinary member functions and member properties require a non-null
dispatch receiver and are skipped during applicable lookup so applicable
nullable-receiver extensions (matching both receiver nullability and
call arguments) are selected and recorded first; only when no applicable
nullable-receiver extension answers the call does selection report
`K12004`/`K12008` and fall back to unsafe-member recovery. Source member
extensions, including those in local classes, resolve their receiver
through the same candidate signature builder as other declared
extensions, using the member's declaration scope and own type
parameters. The class prefilter (`invocation_types::receiver_classes`)
resolves the receiver of a source member extension, one of a local class
included, in its declaring class's lexical scope
(`vlie_resolve::resolve_type_ref_to_id_in_class_scope`) with both its
own and the enclosing class's type parameters, so a nested receiver type
that shadows a classifier of the same package isn't rejected before
selection. The signature of an extension holds its receiver type
(`Candidate::extended`), resolved once, in its declaring file, the
enclosing class's scope and type parameters, and its own type
parameters. The signature of a member extension is read through its
dispatch receiver, whose class gives the declaring class's type
parameters their arguments in the extension receiver, the parameters and
the result. Lookup finds each function together with that receiver
(`receivers::Reached`), and applicability, selection and the result's
type read the pair. One declaration is a candidate through each implicit
receiver that has it, innermost first, so where the inner `Scope<Int>`
takes no `List<String>`, the outer `Scope<String>` gives `pick`. A bare
name asks each implicit receiver as the extension receiver in turn
(`bare_call_priority::nearer_extensions`), for the member extensions of
a function literal's receiver as for those in lexical scope. The search
is the same before the callbacks have types, when it gives them their
expected inputs (`bare_call_applicability::candidates_by_shape`), and in
the final selection (`bare_call_applicability::callees`). On a
`Scope<String>`, `fun List<T>.pick(): T` extends `List<String>` and
returns a `String`. Candidate receiver selection
(`kotlin_call_candidate::extension_receiver`), generic extension
constraints (`candidate_preparation::extension_constraint`), receiver
type-argument solving
(`extension_overload_mapping::receiver_type_args`), and extension
callable references (`walk/callable_ref/candidates.rs`) all read
`Candidate::extended`. For a generic extension
(`walk/delegate.rs::solve_receiver`), a declared receiver type that
names none of the extension's type parameters is checked by subtyping,
as for a non-generic extension, because the solver bounds type variables
only. So `fun <R> Box<Boolean>.map()` takes no `Box<String>`. Member
lookup is incomplete when the receiver bounds are `Unresolved` or any
retained class has an incomplete hierarchy. The hierarchy check reads
`DirectSupertypes.complete` for the class and its ancestors (SPC-0600),
including written source and bytecode edges and modeled Kotlin builtins.
Scope selection on an incomplete written or implicit value receiver is
inconclusive. A bare recovery extension call with an incomplete
enclosing implicit receiver also leaves the tower inconclusive. Argument
application and overload ambiguity diagnostics cannot be decided by the
recovered extension candidates in these cases. Extension-function values
and local extension functions
(`extension_receiver_match::receiver_accepts`) check full
`SubtypeChecker::is_assignable` (type arguments included) when both the
receiver and bound are free of error and solver state, falling back to
`receiver_bound_classes` as a class-only prefilter against the
receiver's erased nullable classifier, leaving `Open` and `Unresolved`
receivers unrestricted. An invocation of a receiver-function value with
an implicit or written extension receiver keeps both the actual receiver
and its declared slot on the candidate. The selected candidate supplies
that pair to builder inference (SPC-0560). For library extensions, the
ambiguity check can group mapped declarations with equal parameter
lists, vararg status, and default counts when each is at least as
specific as the other. The mapped projection comparison uses the default
count, vararg status, and vararg element type. Recording the
declaration-order parameter types for lowering facts does not affect
this comparison. Receiver specificity compares the declared extension
receiver types, using the receiver classifier when its declared type is
unresolved.

Kotlin specificity compares parameter types by subtyping, reading a
platform subtype at its non-null bound. On the JVM a flexible primitive
wrapper is nevertheless less specific than a rigid non-null primitive,
following kotlinc's JVM specificity comparator. Between unrelated number
types an `Int` parameter beats any other integer and a `Short` a `Byte`,
a `UInt` and a `UShort` do the same among the unsigned types, and a
`Double` beats a `Float` (`kotlin_view::is_preferred_number`). So `f(1)`
picks `f(Short)` over `f(Byte)`, while `f(Long)` against `f(Short)` is
ambiguous (`K06008`).

- **Explicit type arguments in Kotlin selection (`walk/kotlin_call.rs`,
  `walk/kotlin_call/mapping.rs`, `walk/kotlin_call/selection.rs`,
  `walk/kotlin_call/diagnostics.rs`)**: A Kotlin call with explicit type
  arguments filters candidates through `explicit_type_arg_count_fits`
  across expected-target collection (`apply_expected_argument_mapping`),
  scope/extension lookup, disagreement detection, and final selection
  (`with_explicit_type_args`). In final selection, matching candidates
  have their witnesses substituted and wrong-count candidates are
  dropped; when no candidate matches, all candidates are retained as
  `TypeArgFit::WrongCount` for recovery and excluded from applicability
  and callback-shape filtering. Recovery typing (`typed_candidate`) and
  call-application diagnostics (`recovery_entries`) prefer matching
  type-parameter-arity candidates when any exist and fall back to
  wrong-count candidates only when none match. Incompatible actual
  arguments to a count-matching candidate with resolved witnesses are
  diagnosed during applicability (`K11003`); invocation inference
  verifies declared witness bounds separately (`SPC-1620`).
- **Varargs in overload selection (`walk/kotlin_call/selection.rs`)**: A
  function with a `vararg` parameter competes with the others, each of
  its arguments checked against the element type. Between two equally
  specific candidates the one without a `vararg` parameter wins. Every
  element mapped to a generic candidate's `vararg` parameter constrains
  its type parameters, so function values of `() -> A` and `() -> B`
  passed to `vararg p: () -> T` infer `T` from both `A` and `B`, and
  values that violate `T`'s declared bound leave the candidate
  inapplicable.
- **Selection before attribution (`kotlin_call_postponed.rs`,
  `invocation_and_lambda_attribution.rs`,
  `vlie-inference-expressions/src/operator_attribution.rs`)**: A lambda
  that writes no parameter type, or a suspended nested call, can have no
  target because the candidates expect different types or a type
  parameter is still unsolved. The call, operator calls included, then
  first selects from the lambda shapes, its other arguments and
  specificity, over the same constructors and argument types as its
  final selection. The unique candidate's parameter types the argument,
  so `{ get() }` resolves `get` on the receiver of an `App.() -> Unit`
  parameter chosen over a `() -> T` one. The candidate's parameter types
  a lambda only when the lambda's receiver and parameters are known from
  it. Without a unique candidate, or with an input still unsolved, the
  lambda keeps the target it had, or none. It selects none of the
  members the body can't access (`CallCandidates::Inaccessible`).
- **Operator candidates (`walk/operator_selection.rs`)**: The argument
  targets of an operator call, the calls of `get` with several indices
  included, come from the functions its final selection finds: the
  applicable `operator` members, else the `operator` extensions, so a
  function of the same name without the modifier gives no target. A
  lambda's shape rules out parameters that take no such function, as for
  a call by name (`potentially_applicable`), so `handlers += { it }`
  adds one element rather than meeting `plusAssign(Iterable<T>)`. One
  stands in only where no operator function takes the call, and a
  `plusAssign` without the modifier never ahead of an operator `plus`.
- **Generic and non-generic candidates (`walk/kotlin_call/selection.rs`,
  `applicability.rs`)**: When no applicable candidate is uniquely most
  specific, a non-generic one ranks above every generic one. Callable
  references take no part in this rule. Candidates annotated with
  `@kotlin.internal.LowPriorityInOverloadResolution`
  (`vlie_def::has_low_priority_in_overload_resolution`, resolving source
  imports, aliases, and package identity so unrelated same-named
  annotations are ignored) are deprioritized whenever any
  normal-priority candidate applies (`kotlin_call/priority.rs`).
  Same-package bytecode library callables from distinct owner classes
  are deduplicated in `is_unique` only when their full original unmapped
  Kotlin signatures (declared parameter names, default/vararg flags,
  alpha-equivalent declared parameter and extension receiver types)
  match (`duplicate_library_projection`). Tracked per-compilation,
  per-package facade tables (`vlie_def::unit_kotlin_facades` and
  `vlie_def::package_facade_units`, built from per-file
  `file_kotlin_facade` summaries) identify each source file's JVM facade
  class without loading ASTs or scanning every workspace file. The
  shared `vlie_def::classpath_facades` query—used by unqualified package
  scopes, explicit imports, and package-qualified calls—shadows a
  classpath facade only when that archive is the compiled output of the
  declaring source compilation's own class output directory, so removed
  source members never leak from stale compilation outputs while
  independent third-party library facades remain visible. Member
  extensions on generic dispatch receivers take the dispatch receiver's
  type arguments on both explicit and implicit receiver paths
  (`Candidate::extended`). Extension-receiver applicability
  (`KotlinCandidate::check_extension_receiver`) adds generic receivers
  mentioning the candidate's own type parameters to the open solver
  constraints and directly subtype-checks concrete or function-type
  receivers against the call receiver. Member lookup hides
  `java.lang.Object`'s JVM-only methods (`getClass`, `notify`,
  `notifyAll`, `wait`, `finalize`) from receivers that inherit their
  `Any` members. A receiver whose class is explicitly `java.lang.Object`
  has its declared JVM methods. Type-qualified static calls exclude
  static methods inherited from superinterfaces. Pre-attribution target
  synthesis (`resolve_call_targets`) builds shared
  `Expected::CallbackInputs` for both member and extension overload
  sets, restricts receiver-as-first- parameter arity matching
  (`literal_meets_function_type`) to anonymous functions rather than
  lambda literals, and searches extension candidates on `Function` and
  `Flexible` receivers as well as when an argument is a callback,
  suspended call, or nested call.
- **Class names as callees (`walk/call.rs`)**: A name that is a class
  calls one of its constructors that takes the arguments. When no
  constructor is both applicable and accessible, an applicable `invoke`
  operator of the class's companion or of the object answers; when no
  applicable companion `invoke` exists, a hidden constructor still
  reports `K04002`. A generic Kotlin constructor call reports `K10003`
  when a class type parameter remains unconstrained. A SAM conversion
  constructs a `fun interface` or a Java functional interface, inferring
  omitted interface type arguments from the attributed function argument
  when neither explicit arguments nor a usable expected interface type
  supplies them (`infer_sam_constructor_type`). If a contextual SAM type
  cannot accept the function argument, recovery retains the
  independently inferred SAM class for enclosing overload selection.
  Nullability checks still read the written or contextual result
  promise.
- **Constructor calls (`infer_constructor_call`)**: The accessible
  primary and secondary constructors compete using the mapped argument
  types. `vlie_def::map_kotlin_arguments` handles named arguments,
  Kotlin 1.4+ mixed positional-named arguments, omitted defaults,
  varargs, and trailing lambdas for Kotlin declarations with known
  parameters. The argument targets for Kotlin `this` and `super`
  delegations use the class instance's or declared supertype's type
  arguments during pre-attribution and final selection, so nested
  generic constructor calls can solve against the delegated signature.
  Local Kotlin classes read their constructor declarations from the
  enclosing body. Kotlin annotation classes supply their primary
  constructor. Java source and class-file constructors without Kotlin
  parameter metadata take positional arguments, including Java record
  constructors. A Kotlin class file supplies the constructors its
  metadata declares. Each positional vararg element is checked against
  its element type, while named and `*spread` vararg arguments check
  compatibility against the vararg parameter's Kotlin array type
  (`kotlin_view::vararg_parameter`). Specificity chooses among
  applicable candidates and prefers fixed arity and fewer omitted
  defaults when the types are equally specific. A unique winning
  constructor member supplies its owner and member index to
  `constructor_resolutions`. Calls without a unique applicable
  constructor member supply no constructor target and emit argument-
  mapping diagnostics (`K11002`–`K11009`) via
  `diagnose_kt_mapping_errors` when no constructor is hidden by
  visibility. An implicit default construction of a source class records
  the class as the callee in `path_resolutions` and supplies the class
  type. Ordinary constructor calls, including qualified calls to nested
  Java and Kotlin classes, use the same open class-type-parameter
  candidates for argument targets and overload selection. Partial
  completion constrains the constructed type against the expected result
  and incorporates ordinary argument types before attributing callbacks.
  The resulting class arguments instantiate functional and SAM parameter
  types, including their return types. Written type arguments supply the
  instantiation directly. A class argument that neither the arguments
  nor the target decide is the error type in its place, and the others
  are kept (`generic_class_type`): `Pair("a", emptyList())` without a
  target is a `Pair` of a `String` and a `List` of an unknown element,
  never a raw `Pair`. A constructor that would take the arguments but
  isn't visible reports `K04002`, in a call, a supertype's constructor
  call and `super(...)` alike. Argument attribution retains the open
  signatures of hidden constructors and constructors of sealed or enum
  classes for recovery. A viable visible constructor supplies the
  argument targets first, then an applicable companion or object
  `invoke`, then the rejected constructor signatures. Recovery types
  lambda inputs and bodies without making the rejected constructor
  eligible for selection.

### Package-qualified calls

A Kotlin call `a.b.f()` whose first name means no value or type looks up
non-extension top-level functions `f` in package `a.b`, from workspace
source and the reading compilation's Kotlin classpath facades
(`package_qualified_functions`, `qualified_call_candidates.rs`). Binary
lookup uses the Kotlin declaration name and signature supplied by facade
metadata. Selection compares these functions with the package
classifier's constructors, including constructors of a class named by a
type alias, using receiverless Kotlin applicability and specificity. An
applicable factory can answer the call when the classifier has no
applicable constructor. When no function or constructor applies, an
applicable `invoke` on the classifier's object or companion answers. A
private source function of another file is no candidate.

### Inherited member lookup and field access

- **Receiver-aware lookup**: When the receiver is
  `Applied(T, args, outer)`, `lookup_method_in_type` searches `T` and
  its `parameterized_supertypes` closure (after `capture_receiver`)
  before falling back to scope-based resolution (REQ-2300, REQ-2320).
  Simple-name calls inside a local or anonymous class to its own
  declared methods read signatures via
  `vlie_hir_queries::local_or_anon_member_method` (including generic
  methods), and a local class constructor's explicit or implicit
  `super(...)` call resolves its superclass through
  `supertypes::local_supertypes`, which keeps the type arguments of its
  clause.
- After Java overload selection, `infer_call_combine` checks whether the
  selected method needs an instance. A simple call uses the nearest
  enclosing class that declares or inherits the method. A type qualifier
  supplies no instance. When that receiver is unavailable, inference
  reports `J07001` and retains the selected method and result type
  (`SPC-1160`).
- A call through `super` checks the modifiers of its selected method
  through the declaration reader, including inherited and binary
  members. Both languages read the selected signature's effective member
  scope, which includes implementations from Kotlin and processor
  delegation. An incomplete scope cannot establish an absent
  implementation. An abstract target without an implementation reports
  `J07005` or `K07005` according to the caller's language, retaining the
  selected signature and result type (`SPC-1160`, `SPC-1580`).
- **Java record synthesis**: Record canonical constructors and component
  accessors are synthesized during ItemTree extraction, so
  `new Point(1, 2)` and `point.x` resolve with the component types
  (REQ-8488, REQ-8489).
- Java arrays, type variables, captures and intersections search
  `java.lang.Object` when their bounds supply no method of the requested
  name. The resulting receiver selection drives both typing and
  applicability diagnostics. Array `clone()` returns the array type (JLS
  10.7). The result of `getClass()` uses the erasure of the original
  receiver (JLS 4.3.2), which for an array is the array of its element's
  erasure (JLS 4.6), so a `T[]` gives `Class<? extends Object[]>`.
- Record creations use the canonical constructor and any declared
  overloads (REQ-8488, REQ-8489). Source and local records supply
  component types through the declaration collector, including implicit
  parameters of compact constructors. Compiled records supply their
  class-file constructors.
- **Cross-hierarchy selection and ordering**:
- `CallMembers` filters out inaccessible members, private supertype
  methods, and interface statics, searching the combined candidate set
  across the hierarchy first so a stricter inherited overload (such as
  `put(long, long)`) beats a looser subclass overload
  (`put(Long, Long)`).
- `overriders_first` orders supertypes so an overriding subinterface
  answers before an overridden superinterface (REQ-5716). A member that
  a class overrides by delegating an interface with `by` is no candidate
  for a call, a property read or a member extension on that class: the
  delegated one of the same signature takes its place (`SPC-1640`). An
  overload of another signature and a Java `default` method stay
  candidates.
- Two passes of decreasing strictness prevent a same-named, inapplicable
  member on a subclass from shadowing an applicable inherited overload
  (REQ-2321).
- `type_selection_among` retains distinct methods from all bounds of a
  Java receiver; `merge_abstracts` applies JLS §15.12.2.5 to choose the
  abstract method with the most specific result among
  override-equivalent signatures.
- Kotlin explicit-receiver calls select among all applicable members of
  the receiver type before consulting the scope tower for applicable
  extensions. Recovery among inapplicable members is available after the
  extension search.
- Kotlin function-type bounds contribute the members of their
  parameterized function class. A function-type parameter takes an
  argument whose class, supertype or type-variable bound is that
  function class (`SPC-0510`).
- **Read-only applicability and check-phase poly re-typing (JLS
  §18.5.1–§18.5.2)**: During Java overload selection,
  `walk/overload.rs::is_applicable` (`solve_for_applicability` /
  `nested_call_fits`) checks nested generic calls, diamonds, and
  reference conditionals read-only (`&InferenceContext`) without writing
  provisional expression types or diagnostics. After selection chooses a
  winner, the check phase invokes `retype_and_record_poly_argument` to
  re-type poly arguments against the selected candidate's formal
  parameter and record final expression types (REQ-2322, REQ-2323).
- **Field and property access (`walk/resolve.rs::infer_field_access`)**:
  Handles captured receivers, type-parameter bounds, primitive
  dereference (`J08003`), Java array `.length` (including `J04004`),
  package-qualified static prefixes, Kotlin multi-file facades,
  inherited fields via `parameterized_supertypes`, and Java `getX`/`isX`
  getters read as Kotlin properties (`java_property::find`, REQ-9917).
  In both languages the receiver is evaluated standalone, with no
  expected type, so the type expected of the access binds no type
  argument of the receiver. Kotlin ordinary member lookup excludes
  extension properties, which require a separate extension receiver, and
  excludes Java `static` fields and Java and Kotlin enum entries on
  instance receivers (`is_static_value`, under
  `FieldScope::InstanceOnly` in `vlie-inference-bodies` and
  `ClosureFieldScope::InstanceOnly` in `vlie-name-resolution`), so such
  a member neither hides an inherited instance field nor shadows a
  synthetic property or extension property while static type qualifiers
  and Java lookups retain full field access. A decoded Kotlin property
  takes precedence over its same-named JVM backing field for Kotlin
  receiver access, including the visibility check and recorded member
  identity. Across a Kotlin receiver's supertypes and across all member
  classes of a multi-bound type parameter or smart-cast intersection, an
  inaccessible Java field (source or bytecode) never hides an accessible
  inherited Kotlin property of the same name, while a declared Java
  instance field still hides an inherited Java field of its name. For
  accessible properties on Kotlin intersection bounds, a `var` takes
  precedence over a `val`, supplying both accessors and the mutable
  property's type. Between properties of the same mutability with
  compatible read types, the more specific read type is selected. When
  no accessible member property exists across any site, an inaccessible
  field or property yields to the property of a getter the code can
  access, then to an extension property. When neither exists, the access
  resolves to the inaccessible member, and one declared in source is
  reported (`K04002`). A private member of a Java class file is
  inaccessible, and so are a package-private one of another package and
  a `protected` one outside its package and subclasses. A Kotlin
  package-qualified selection can resolve to a non-extension property
  declared in workspace source or in a Kotlin library on the classpath,
  and the qualifier walk accepts such a property as a segment that later
  names select from. A value or type with the leading segment's name
  hides the package. Inference records the declaring file facade and
  member index for the property and uses its declared type. A read that
  no further `.` segment follows, `?.`, `::` and indexing included, in a
  package that declares nothing and holds no subpackage of that name,
  reports `K06004` at the name (`SPC-1570`). A package that Kotlin
  source gives only functions, properties or type aliases, itself or in
  a subpackage, is a package to Kotlin code, so it qualifies reads and
  calls and is imported as one with classes is (`package_exists`, which
  takes the asking language). For a receiver that carries an inferred
  DataFrame schema, the Kotlin compiler-plugin model supplies the
  schema's column property at the extension-property stage. The
  generated property precedes ordinary extensions on that receiver and
  uses the schema declaration's instantiated member type (`SPC-0540`).
- **Writes to the property of a Java getter (`walk/setter_access.rs`,
  `walk/java_property.rs`)**: A write to the property calls the setter
  named after the getter, `setName` for `getName` and `setOpen` for
  `isOpen` (REQ-9971). The setter is an instance method with one
  parameter that is no `vararg` and no type parameters of its own, and
  may return any type. Its parameter has the getter's type. A type whose
  nullness Java leaves open matches either nullness, at any depth, and a
  `@NotNull` type doesn't match a `@Nullable` one, so a primitive
  doesn't match its `@Nullable` box. A parameter of a supertype of the
  getter's type also pairs where a supertype of the receiver pairs the
  accessors these override. `=` records the setter as the target's call
  resolution. `++`, `--` and a compound assignment that writes back keep
  the getter there and record the setter in
  `InferenceExtras::update_setters`. A property with no such setter is
  read-only (`K21002`), unless a supertype doesn't resolve, and one
  whose setter the code can't access is reported (`K04003`) unless the
  getter is hidden too, which the read of the property reports
  (`K04002`).
- **Lexical nested-type resolution (JLS §6.5.5)**:
  `resolve_type_ref_with_owner` and `resolve_type_ref_with_type_params`
  search the declaring class's nested types and lexically enclosing
  classes outward before imports and packages (REQ-2324). Body-class
  signatures use the shared `resolve_body_class_member_type_with_params`
  resolver. It reads a method's own type parameters before its class's
  lexical name scope and supplies that class to enclosing-instance type
  resolution, keeping outer arguments in inner-class parameter and
  result types. Source method references read their signatures in the
  declaring class's scope; local class constructor references and
  diamonds read the same body-class signatures as explicit constructor
  calls.

### Varargs

- Java calls to a signature-polymorphic method use standalone argument
  types and the invocation result rules in `SPC-0580`.
  `DeclaredSignature`, `Declared`, and `Candidate` preserve the
  declaration flag independently of variable arity. Kotlin calls use
  ordinary parameter matching.

- **Flagged-array representation and cross-language asymmetry**: Java
  source `T...` parameters (methods, constructors, and record
  components, with outer or element nullability determined by the
  annotation family in SPC-0500), bytecode (`ACC_VARARGS` read into both
  `MemberKind::Method::is_vararg` and
  `MemberKind::Constructor::is_vararg` in
  `vlie-library-index/src/class_parser.rs` and mapped to
  `Modifiers::VARARG` in `vlie-declaration-index/src/decl_provider.rs`),
  and Kotlin's JVM projection (`jvm_projection.rs`) model varargs
  parameters as a `Modifiers::VARARG`-flagged `TypeRef::Array` (`T[]`),
  not bare `T`. Modeling Java `T...` as flagged `T[]` allows overload
  resolution to expand the varargs tail (`T` per element) and accept a
  direct `T[]` argument while distinguishing `T...` from plain `T[]`
  strictly through `Modifiers::VARARG` rather than a trailing-array
  heuristic (REQ-2346, REQ-7911). By contrast, Kotlin's declared view
  (`collector/kotlin/decl.rs`) keeps `Modifiers::VARARG` on the
  unwrapped element type `T` (matching `Candidate::params`).
- **Propagation and consumer invariants**:
  `vlie-name-resolution::bytecode_member_arity`,
  `vlie-inference-bodies::member_parameters::declared_signature`, and
  `Candidate::of` all key off `Modifiers::VARARG`
  (`Candidate::varargs`). Every declaration origin and every consumer
  that builds, substitutes, or compares parameter lists must preserve
  `Modifiers::VARARG`, because dropping or ignoring the flag silently
  treats `T...` as `T[]` (which JLS §8.4.2
  signature/override-equivalence in `MethodSignature` and synthesized
  record fields and accessors for varargs record components deliberately
  rely upon). Preserving the flag also lets `J11004`
  (`VarargsArgumentMismatch`) pinpoint the specific non-convertible
  element argument of a single varargs candidate while keeping direct
  `T[]` passes valid.
- **Arity, expansion, and coupling invariants**: Arity checks accept
  `arg_count + 1 >= params.len` for varargs candidates (REQ-2330).
  Varargs arity eligibility (REQ-2330), element expansion (REQ-2331),
  nested poly-expression target propagation and joint solving
  (REQ-2333), and JLS §15.12.2.5 most-specific selection (REQ-2334) are
  coupled constraints that cannot be relaxed independently: enabling
  varargs arity without nested poly target propagation and joint solving
  causes nested generic calls like
  `Stream.of(Tuple.of(Tuple.of(1, 1), "a"))` to fail invariant outer
  checks, and enabling varargs arity without most-specific comparison
  across all applicable candidates allows an unconstrained generic
  varargs sibling (`of(T...)`) to beat a more specific fixed-arity
  overload (`of(Comparator<? super T>, T)`).
- **Source and bytecode expansion**: Both source and classpath callees
  walk `parameterized_supertypes` to the declaring ancestor via unified
  `Candidate::of` (`walk/candidate.rs`, REQ-2344) and
  `invocation_and_lambda_attribution::resolve_call_targets`, converting
  wildcard receiver arguments through `java_captured_type_args` (Java)
  or `type_args_as_solved` (Kotlin, REQ-2345). For Java, vararg element
  phase (`java_argument_mapping::formal_at`, REQ-2331, REQ-8550,
  REQ-8552) rather than pre-selection, while a single trailing
  array-typed argument takes the direct array pass per JLS §15.12.4.2
  (REQ-2332). For Kotlin, `generic_param_types` folds
  `ctx.current_expected` into early expected-type computation when
  resolved (REQ-2333), and `callback_signatures::expand_vararg_params`
  expands trailing arguments past fixed arity to the element type; at
  equal arity (`arg_count == declared.len`), `vararg_slot_takes_element`
  distinguishes direct-array/`null` pass (array type), element pass
  (element type), or undecided (`None`, pushing no guess).
- `type_through_receiver`
  (`java_member_attribution::type_receiver_selection`) compares
  applicable candidates with JLS §15.12.2.5 specificity over fixed and
  variadic shapes (REQ-2334).

### Constructors and diamond inference

- **Constructor overload resolution
  (`invocation_attribution::diagnose_constructor_call`)**: Runs JLS
  §15.9.3 / §8.8.7.1 phased overload selection for Java `new`
  expressions, anonymous class creations, and `this(...)`/`super(...)`
  calls — filtering inaccessible and cross-package `protected`
  constructors (JLS §6.6.2.2), checking default zero-argument
  constructors on source and local classes, recording
  `constructor_resolutions`, solving generic constructors via
  `java_invocation_completion::infer_generic_invocation`, and diagnosing
  argument mismatches (`J11001`, `J11002`, `J11003`, `J11004`,
  `J11006`). Local constructors use the declaring body's member indices
  and class type parameters. Local and anonymous declarations share
  their enclosing top-level class's private access (JLS 6.6.1).
- **A creation with no accessible constructor** (`new`, an anonymous
  class, `this(...)` or `super(...)`) selects among the inaccessible
  ones, as javac checks access only of a constructor that applies
  (`Resolve.selectBest`). When none applies, the call is reported by its
  arguments (`J11001`, `J11002`, `J11003`, and `J10001` for a diamond).
  A lone constructor that applies reports `J04001`, a diamond included.
  Where the overload set compared holds another constructor, the access
  error folds into `J11002`, or `J10001` for a diamond. A creation that
  reports either of these is diagnosed no further and records no
  constructor resolution.
- After selecting a non-diamond constructor (`new`, `super(...)`,
  `this(...)`), `diagnose_constructor_call` completes deferred poly
  arguments (generic method invocations still at applicability
  inference, diamonds, lambdas, and method references): generic
  constructors run
  `java_invocation_completion::infer_generic_invocation` (and `finish`),
  while non-generic constructors run `check_selected_arguments` ->
  `java_member_attribution::check_arguments`, re-typing each poly
  argument via `retype_and_record_poly_argument` against the selected
  constructor's instantiated formal parameter (or varargs element type
  via `formal_at`), skipping any formal that still names unsubstituted
  class or own type parameters, so `method_type_args` and final
  expression types are recorded for downstream invocation lints
  (`J09016`, `J09017`, `J09011`).
- **Diamond inference (`diamond_constructor_candidates`,
  `solve_diamond`)**: Handles source classes, bytecode classes, local
  classes, anonymous diamond creations (including interfaces
  `new Publisher<> {}`), and generic constructors by combining class
  type parameters (`0..cls_count`) and constructor type parameters
  (`cls_count..`) into synthetic generic candidates with distinct owners
  for JLS §18.5.4 specificity (REQ-2302).
- Target types propagate through supertype chains
  (`Set<String> s = new TreeSet<>(cmp)`).
- **Poly arguments and conditionals (`REQ-5642`, `REQ-5644`)**: A
  reference conditional argument to a diamond constrains the constructor
  parameter by each arm independently (and takes the parameter's type
  per JLS §15.25.3 when both arms fit). `solve_diamond` retypes poly
  arguments (generic calls, nested diamonds, and conditionals with a
  poly arm) against the provisional solution from the remaining
  arguments even without an outer target.
- **Two-step diamond diagnosis and applicability**:
  `diagnose_constructor_call` runs `diagnose_call_application` in
  diamond mode with no arity pre-filter across overloads, reporting
  `J10001 DiamondInferenceFailure` on failed selection (keeping
  `J11003`/`J11004` only when a single constructor rejects an argument
  whose parameter mentions no type parameter). When constructor
  selection succeeds, `diamond_applicability_fails` runs an
  argument-only applicability solve (excluding the target type so
  target-only contradictions remain `J08001` rather than `J10001`) and
  fires `J10001` if every arity-matching constructor produces
  contradictory bounds. Diamonds on non-generic types also report
  `J10001` (REQ-6019, REQ-6020).
- **Unchecked diamonds**: `erased_unchecked_diamond` types every diamond
  creation that applies only by an unchecked conversion: plain,
  anonymous, or typed again as a poly argument. It infers the class's
  type arguments without the target, records them in `method_type_args`
  for the lints, and gives the erased class (JLS §15.12.2.6, §18.5.2.1).
- **Anonymous diamond creations**: Run constructor selection against the
  extended class (`diagnose_constructor_call` with `diamond = true`)
  followed by `check_anonymous_diamond`, which verifies denotability
  (`Solution::denotable`) and reports `J10001` on capture or
  intersection arguments. `infer_anonymous_diamond` returns the
  anonymous class's supertype, which is raw and has no argument to
  verify when the creation is unchecked.
- Legacy `TypeVariableOccursMoreThanOnce` is not modeled (REQ-2304).

### Method references (`walk/func.rs`)

Bound references on local and anonymous classes use the full method set
from `ReferenceSite`. The target function type selects among overloads,
including methods of equal arity.

`infer_method_ref_combine` resolves `receiver::method`, `Type::method`,
`Type::new`, and `T[]::new`. `ReferencedMethod` is built once from
`Candidate::of` for both source and bytecode declarations so standalone
instantiation and joint solving read the same signature:

- Determines bound vs. unbound vs. static shape, prepending the receiver
  parameter for unbound instance references.
- For a type variable, capture, or intersection, `reference_members`
  gathers methods from every applied bound in declaration order. It
  counts a shared inherited declaration once and retains the
  contributing bounds' type arguments for substitution. The receiver
  parameter of an unbound `T::m` is the symbolic type variable `T`, even
  when a later bound supplies the method. Inference records that type on
  the qualifier path and keeps the reference unbound when checking it
  against the selected target.
- **Explicit method type arguments (`REQ-5820`)**: Explicit type
  arguments after `::` (`Expr::MethodRef::type_args`, lowered from the
  post-`::` `TYPE_ARG_LIST` in `lower_java/expr.rs`) are resolved in
  body scope by `method_ref_type_args` and passed as `exact` bounds to
  `ReferencedMethod::instantiate`, making the reference exact per JLS
  §15.13.1 when single, non-varargs, and non-raw.
- **SAM context**: Matches arity with bound/unbound/static adjustment
  and returns the SAM interface type (REQ-2310). When the SAM return
  contains an unsolved outer inference variable, builds a `Function`
  from the referenced method's signature with class and method type
  parameters solved from the SAM parameters (JLS §18.5.2, REQ-2311).
  During attribution of an inexact Java reference, the enclosing call
  checks this signature against the target with its input types already
  instantiated, which permits an `Integer` input to a `long` parameter
  by unboxing and widening (JLS 5.3, 18.5.2.2). For a constructor
  reference `C::new` with an unsolved SAM return,
  `constructor_ref_signature` returns the constructor's parameters and
  created class type with generic class type arguments inferred from the
  SAM parameters as for a diamond (`REQ-5745`); in the check phase, raw
  generic constructor references with unresolved class type arguments
  join via `raw_generic_constructor_reference` in
  `vlie-inference-candidate-mapping/src/java_argument_mapping.rs`
  (`REQ-5836`).
- **No SAM context**: Constructs `TypeKind::Function` from the resolved
  method signature (REQ-2312).
- **Parameterized qualifiers**: Lowering reads the qualifier's class or
  array type CST, preserving its type arguments in
  `Expr::MethodRef::type_ref` (`ArrayList<Double>::new`,
  `Foo<Integer>::valueOf`). The reference site records qualifier
  arguments separately from explicit arguments after `::` (REQ-2313).
  The qualifier type retains enclosing class arguments, and an exact
  unbound reference uses the qualifier type as its receiver parameter. A
  bare generic inner class qualifier takes its class arguments from the
  SAM receiver when that receiver is parameterized. When the instance
  member is reached through a raw type, its parameter and return types
  are erased to their declared bounds, including the method's own type
  parameters (JLS 4.8, 15.13.1).
- **Exactness and ambiguity**: `exact_method` and `exact_constructor`
  implement JLS §15.13.1 exactness; `overload::search_is_ambiguous`
  detects ambiguous compile-time declarations; inexact method references
  join the enclosing call's constraint set via `JoinedKind::MethodRef`,
  with fresh method variables for generic references whose result
  depends on them, or an attributed signature for references whose
  method type is already resolved.

### Lambda and method-reference body-shape narrowing

`functional_shape` and `lambda_body_compatibility` (`walk/overload.rs`)
classify lambda bodies for value- and void-compatibility (JLS §15.27.2),
plus method-reference arity and exact-reference parameter/return
compatibility (JLS §15.12.2.1):

- **Block bodies** use `collect_reachable_returns` to distinguish bare
  and value returns outside nested lambdas. For a block with no returns,
  `vlie_resolve::completion::can_complete_normally` applies JLS §14.22.
  The block is void-compatible and is also value-compatible if it cannot
  complete normally (JLS §15.27.2). A switch with a default and only
  throwing exits qualifies. A reachable break from that switch allows
  normal completion.
- **Kotlin callback shape** checks the literal's parameter list against
  the function or SAM signature, including an implicit `it`. Kotlin
  lambda blocks return their last expression and may coerce it to
  `Unit`, so Java's explicit-return body classification does not exclude
  a Kotlin candidate.
- **SAM target applicability** (`walk/functional.rs`,
  `subtype_checker/functional.rs`): `SamRule` names the eligibility rule
  of the body's language. Java lambdas use the structural rule (JLS
  §9.8–9.9), under which an interface declared `sealed` is none. The
  Kotlin rule depends on the target's declaring language. Kotlin
  functional interface conversion requires a `fun interface`
  declaration. Java SAM conversion in Kotlin accepts a Java interface
  with one effective abstract method without a `fun` modifier, except a
  `sealed` one for a compiler from 2.5.0 on (SPC-0180). The target's
  declaration determines eligibility even when its abstract method is
  inherited from an interface in another language. Both rules share
  abstract-method classification with assignability and overload checks
  and use the same signature substitution to extract the function type
  (REQ-2058). Primitive, boxed, and primitive-array overrides of Java
  methods use the canonical parameter representations and Kotlin
  override rules (SPC-0510). Kotlin function-type classes retain their
  function-type treatment and interfaces of unknown origin remain
  eligible for structural inspection.
- **Unreadable-SAM tolerance and non-emptying fallback**: In
  `shape_matches`, when `extract_sam_signature` returns `None`, only
  types known to be non-functional (`is_never_functional`: in Java,
  classes, enums, records, arrays, primitives, or interfaces where
  `is_functional_interface == Some(false)`; in both languages, an
  interface the body's `SamRule` converts no lambda to, a Kotlin
  interface declared without `fun` in Kotlin, `walk/functional.rs`
  `takes_no_lambda`) are excluded; an interface whose SAM cannot be read
  due to a stub or classpath gap stays compatible (`true`). In
  `potentially_applicable`, when no candidate passes fixed or
  variable-arity shape matching
  (`!mask.iter.any(|p| p.fixed || p.variable)`), it returns an empty
  mask (`Vec::new`) so `applicable_by_phase` keeps the unfiltered
  candidate set (REQ-2340, REQ-2341). Hard-rejecting unreadable SAMs
  would turn third-party classpath or stub gaps (such as JUnit
  `assertTimeout(Duration, Executable)` vs.
  `assertTimeout(Duration, ThrowingSupplier<T>)`) into false
  `J11002 NoApplicableOverload` diagnostics, and keeping a lone
  candidate on void/value mismatch lets downstream lambda congruence
  checking report the body error on the lambda itself. Trade-off: where
  a classpath gap hides SAM return types, the filter falls back to the
  unfiltered set and cannot disambiguate void vs. value overloads.
- **Diagnostic-path consistency**: `diagnose_call_application` runs
  `report_no_potentially_applicable` before `potentially_applicable` to
  report multi-candidate shape failures (`J11002`), lone-candidate
  lambda-arity and method-reference faults
  (`J08026`/`J08010`/`J08034`/`J11003`), and neither-compatible lambdas
  (`J10007`), while sharing `potentially_applicable`
  (`lambda_compat_shapes`, `result_shapes`, `lambda_shapes_match`,
  `result_shapes_match`) with `CallSelection` / `select_best_candidate`
  so selection and `J11006` ambiguity diagnosis stay consistent
  (REQ-2342).

### Java single-pass `CallSelection` and diamond creations

Every Java invocation computes overload resolution once as a
`CallSelection`
(`crates/infer/vlie-inference-invocation-checks/src/invocation_checks.rs`)
consumed by both typing and diagnosis:

- **Java receiver calls (`walk/call.rs`,
  `java_invocation_completion.rs`):** `receiver_call_candidates` gathers
  own and inherited methods (including local/anonymous class methods
  from their declaring body, dropping overridden supertype methods by
  erased parameter signature). `select_through_receiver` and
  `type_receiver_selection` select and diagnose applicability before
  invocation inference, as for bare calls. `ReceiverSelection` retains
  the `CallDiagnosis` for the check that reads the typed invocation. The
  selected member's access is checked before applicability, so
  inaccessible inherited candidates can produce `J04001` or an overload
  failure as javac's `Resolve.findMethod` does. Inapplicable calls type
  through `CallSelection::typed_candidate` (`recovery_candidate`); a
  contradictory recovery solve has an erroneous result and its overload
  diagnosis accounts for the failure.
- **Java calls with an unresolved argument:** a type that didn't
  resolve, on its own or as an array element or a type argument, fits
  every parameter. It can apply several candidates, and one in an
  earlier phase than the type it stands for would, as `m(String, int)`
  beside `m(Object, Integer)` for `m(missing, 1)`. Selection reads the
  argument a second time with a fresh type variable for each unresolved
  part, of which only `Object` is a known supertype. A candidate that
  takes it applies whatever the part stands for, and the search ends no
  later than the first phase with one. The call can invoke every
  candidate applicable up to that phase. When these are more than the
  certain ones and their result types differ, the selection is undecided
  and `CallSelection::invocation_type` gives the call, bare or through a
  receiver, the error type. A chained call then reports nothing, as
  after `javac`'s `Attr.checkIdInternal`. The arguments are still typed
  through the selected candidate. A call with one result type for all
  the candidates it can invoke keeps that type. A result that names a
  method's own type variable is no other method's result.
- **Candidate arity:** Arity checks use `Candidate::takes_arity`.
- **Diamond creations:** `typing_diamond_selection` selects once among
  constructors viewed as generic methods over class + constructor type
  parameters (JLS §15.9.3), reusing the selection when argument types
  are unchanged; diagnosis reads the kept selection via
  `made_diamond_selection`.

### Kotlin candidate and scope tower

`KotlinCandidate<'db>` (`walk/kotlin_call/selection.rs`) holds the
invocation signature, dispatch and extension receivers, context
parameter types, declaration modifiers (including `suspend`, `infix`,
`operator`, and `inline`), and the value parameter records with names,
default flags and vararg position. The signature carries the result
type, including the implicit return inferred for an expression body.
Reading the selected result records the implicit-return dependency.
Kotlin metadata supplies the value and context parameter records for
compiled declarations.

- `KotlinSelection` tests a single level's candidates by mapping
  supplied arguments to their effective parameter types and checking
  assignability or solving the candidate's generic constraints;
  partially completed nested call arguments recorded in
  `ctx.nested_calls` are joined into the candidate's constraint session
  for both generic and non-generic overloads. Kotlin index reads and
  writes (`a[i]`, `a[i, j]`, `a[i] = v`, `a[i, j] = v`) and binary
  convention operators (`+`, `-`, `*`, `/`, `%`, `in`, `!in`) isolate
  their receiver and argument operands from the enclosing expected type,
  include their argument operands (`operator_call::convention_argument`)
  in `ctx.call_arguments` so nested generic arguments participate in
  partial completion, and accept open `ctx.nested_calls` arguments
  during `operator_selection::select`. Array index reads (`infer_index`)
  and writes (`record_indexed_assignment`) finalize nested index
  arguments against `Int`, built-in `String.plus` finalizes nested
  arguments against `Any?`, and `IndexedWrite::settle` completes the
  selected `set` candidate against its arguments while preserving
  `call_resolutions` and `method_type_args` (keeping diagnostics for
  plain `a[i] = v` writes and suppressing duplicate diagnostics on
  `a[i] op= v` / `a[i]++` write-backs). A Kotlin call uses one
  applicability rule for fixed and variable arity. Java's phase
  functions assert that their caller is Java.
- When a Kotlin call writes type arguments, only candidates declaring
  that number of type parameters are applicable, including Java methods.
  The same count restricts function, member, and extension candidates
  before expected-type propagation and callback attribution, allowing
  the scope tower to continue past candidates with the wrong count.
  Constructor attribution uses the class type parameters. The written
  arguments substitute into their parameters and result before
  specificity comparison. An underscore type argument leaves that
  parameter in the constraint system while the remaining written
  arguments constrain their respective parameters exactly. Callback
  attribution and final completion use the same partial instantiation. A
  candidate with the wrong count can supply a recovery type when none
  matches. The selected Java generic method's parameterized result
  carries the written arguments into subsequent member calls, including
  the language level's flexible nullability and warning enhancement for
  an explicit nullable Java argument.
- `bare_call_applicability::callees` searches lexical declarations
  (local functions of a lexical block, callable values and local
  classifiers) and implicit receiver levels, then named imports, the
  same package, the default named imports, written star imports and
  default star imports. A default named import (`SPC-0600`) brings in
  the package's functions of the name and the classifier's constructors,
  and like every level it leaves the call to the next one when none of
  them applies, so a star-imported `IntRange(String)` answers a call the
  built-in's constructor can't take. A star import of a class brings in
  the constructors of the classes nested in it. The scope resolver
  groups captured declarations, including local extensions, by the
  enclosing body's lexical block as well. Superclass constructor
  argument expressions of an object literal offer inherited classifier
  constructors after applicable local and captured calls and before
  enclosing class and import levels. A callable value of
  extension-function type offers an implicit-receiver shape where a
  receiver fits and a shape accepting the receiver as the first written
  argument. Expected-type propagation for ordinary bare calls uses the
  same scope lookup. A callable generic extension property is
  instantiated with its implicit receiver before the selected invoke
  supplies targets for its callback arguments. A callable value of a
  class type is eligible in its scope when an accessible member `invoke`
  takes the arguments and the number of written type arguments, and its
  `invoke` candidates come before outer declarations in both callback
  attribution and call selection. A flow-narrowed nullable callable
  value cannot supply the receiver of its own `invoke`.
  `bare_call_applicability` in `vlie-inference-call-completion` checks
  this condition in shape and final selection, allowing a farther
  applicable declaration to win. A scoped extension admitting the
  nullable receiver still makes that level applicable; otherwise the
  nullable value remains available for recovery if no level applies. A
  value whose type or whose class's members aren't all known, as those
  of a compiled class, doesn't end the search when no known `invoke`
  takes the arguments. It remains available for recovery if no outer
  declaration applies, and gives no expected types. The scope resolver
  includes source and binary callable declarations in the corresponding
  package levels only when available at the caller's Kotlin API version
  (`SPC-0720`). Receiver member and extension candidates use the same
  availability rule before overload selection. The
  argument-applicability predicate allows a level with no applicable
  candidate to fall through. The value of a Java getter's property on an
  implicit receiver competes with the level `callees` selects, functions
  and constructors alike (`invoke::bare_java_property_call`).
  Constructors of a classifier participate in the call lookup alongside
  callable declarations of its name, including package-qualified calls,
  local classifiers, and nested classifiers declared or inherited by an
  enclosing class. A classifier with an applicable functional-interface
  constructor or object or companion `invoke` makes its scope
  applicable. Functions and ordinary constructors at that level have
  priority, followed by the functional-interface constructor and then
  `invoke`. Kotlin annotation classes are constructible, including the
  implicit zero-argument constructor of an annotation without an
  explicit primary constructor.
- An explicit receiver's own and inherited members form one level
  (`receiver_members`), excluding member extensions (which require an
  extension receiver of their own) and dropping an overridden supertype
  method whatever nullness either writes. Variable-arity declarations
  compare their JVM array parameter signatures, including when a
  fixed-array method overrides a vararg method. The comparison wraps the
  Kotlin source element type and preserves the array's erased component
  and primitive or reference storage. The selected overriding
  declaration supplies its own argument mapping. A parameter of a
  primitive and one of its box are two methods where Java declares both,
  and so are Kotlin's `Int` and `Int?`. Extensions in scope supply
  successive levels; `extensions_in_scope_matching` filters by actual
  receiver and argument applicability before accepting a level. A
  declaration answers this extension search only as an extension
  function or as a value of an extension-function type with a compatible
  receiver. An implicit lambda parameter with an applicable
  extension-function type is a lexical value at its lambda's scope
  level. Named and captured bindings and implicit parameters share
  receiver and argument selection. The written receiver, including an
  object or companion value, occupies the function type's receiver slot.
  `KotlinSelection` maps and checks the remaining arguments, and the
  function's return type is the invocation result. The same receiver and
  arity shape supplies callback input types, and generic extension
  callbacks can themselves take a function value as a receiver. A
  nullable or otherwise inapplicable value leaves farther lexical levels
  eligible. Dotted calls of `it` merge declarations and enclosing
  implicit parameters in lexical order, including candidates captured
  through class boundaries. Recovery uses the nearest receiver-function
  candidate and reports receiver or call-application errors; an unknown
  parameter recovers silently. Ordinary enclosing methods (including
  builtin and class-file methods), enum constants, and fields or
  properties of other known types do not answer. Ordinary enclosing
  methods therefore cannot shadow outer or default-imported extensions
  of the same name. Flexible bounds and intersection parts expose the
  receiver of a function type; unknown and unsolved types remain
  eligible for recovery. Methods of the explicit receiver remain
  eligible at its member level. Receiver applicability solves the
  declared receiver's generic constraints against the actual receiver,
  including invariant arguments of both the inner class and its
  enclosing class, even if the inner class has no own type parameters. A
  concrete overload with incompatible receiver arguments is excluded
  before specificity comparison. When no extension applies but the
  applicability search encountered a receiver-compatible declaration,
  `extension_applicability::call_names` can recover from the nearest
  receiver-compatible scope. Properties with receiver-function values
  participate in extension selection through the same invocation
  applicability check as local receiver-function values. An extension
  property whose value is invoked separately also competes through
  property call dispatch. A property that cannot be invoked does not
  stop the search for an applicable extension. A search with no
  receiver-compatible declaration does not repeat the visible extension
  lookup for recovery. Member recovery and unresolved-call diagnostics
  consume the empty candidate set.
- For a class-name receiver, the static and nested-class lookup precedes
  the companion receiver. Its type comes from the source declaration or
  Kotlin metadata in the reader's class view (SPC-0720). Extension
  lookup and argument inference use that companion type, including
  imported class-file extensions, omitted default arguments, and generic
  lambda parameter types. method whatever nullness either writes. The
  members of `kotlin.Any` come before those of `java.lang.Object`, which
  Kotlin reads as `Any`, so `toString()` inherited from it by a Java or
  a library class returns a `String` and not a `String!`. A parameter of
  a primitive and one of its box are two methods where Java declares
  both, and so are Kotlin's `Int` and `Int?`. Extensions in scope supply
  successive levels; `extensions_in_scope_matching` filters by actual
  receiver and argument applicability before accepting a level. A
  declaration answers this extension search only as an extension
  function or as a value of an extension-function type with a compatible
  receiver. Ordinary enclosing methods (including builtin and class-file
  methods), enum constants, and fields or properties of other known
  types do not answer. Ordinary enclosing methods therefore cannot
  shadow outer or default-imported extensions of the same name. Flexible
  bounds and intersection parts expose the receiver of a function type;
  unknown and unsolved types remain eligible for recovery. Methods of
  the explicit receiver remain eligible at its member level. Receiver
  applicability solves the declared receiver's generic constraints
  against the actual receiver, including invariant arguments of both the
  inner class and its enclosing class, even if the inner class has no
  own type parameters. A concrete overload with incompatible receiver
  arguments is excluded before specificity comparison. When no extension
  applies but the applicability search encountered a receiver-compatible
  declaration, `extension_applicability::call_names` can recover from
  the nearest receiver-compatible scope. A search with no
  receiver-compatible declaration does not repeat the visible extension
  lookup for recovery. Member recovery and unresolved-call diagnostics
  consume the empty candidate set.
- A Kotlin call with an argument under an unstable smart cast searches
  the whole tower twice (`infer_call_at`), members, extensions, local
  declarations, implicit receivers and package levels alike.
  `Pass::Declared` offers the declared types of the arguments and
  accepts only a declaration that takes them. `Pass::Final` offers the
  narrowed types and recovers where nothing applies. A nearer function
  that needs the smart cast therefore gives way to one further out that
  doesn't. Any other call has the final pass alone. Operators
  (`operator_selection::select`), superclass constructors
  (`check_supertype_constructor`) and the candidates that give a
  callback its input types
  (`bare_call_applicability::candidates_by_shape`) search in the same
  order. The selected function then settles each argument
  (`unstable_smartcast::settle_arguments`, SPC-1680), and a
  functional-interface constructor the one it takes.
- A superclass call selects one constructor of the class as it is
  written, `Named<String?>`, with the types its arguments settle on.
  That outcome decides the visibility report, navigation and
  `delegated_constructors`.
- Within the first applicable level, after checking accessibility,
  selection prefers candidates that do not require a conversion to a
  Java SAM for a Kotlin declaration. Java declarations and overrides of
  Java methods retain ordinary priority, as do Kotlin `fun interface`
  conversions. Java overrides are recognized using the Kotlin view of
  inherited parameter signatures, including mapped primitive types and
  the declaring class's supertype arguments. A member extension has its
  own receiver and receives no Java override exemption. When every
  candidate has the lower priority, selection compares all of them.
  Passing an existing instance of the interface is an ordinary argument.
  For specificity, a converted SAM parameter is compared as its function
  type, including the function types of JVM function classes, using
  flexible platform nullability. If the converted comparison yields no
  unique winner, selection first tries the non-generic declarations. If
  they supply no unique winner, selection retains candidates without SAM
  conversions when any apply and compares the remaining declared types.
  Mutually specific candidates prefer a declaration without varargs,
  then the one with fewer omitted defaults, then a non-generic
  declaration, and then a non-`expect` declaration. Generic specificity
  solves constraints using the declaration's typed upper bounds,
  including recursive bounds of Java source and bytecode methods
  (SPC-0580). Effective generic signatures with equivalent formal
  parameters and bounds after renaming their type parameters compare as
  mutually specific, and identical same-package library bytecode
  declarations deduplicate as one callable across KMP metadata and JVM
  archives. Pre-lambda overload selection rejects untyped lambda
  arguments whose arity or target shape cannot match a candidate's
  resolved parameter type. Member extensions declared on generic classes
  or interfaces take their dispatch receiver's class type arguments when
  checking receiver applicability and forming extension constraints
  (`Candidate::extended`). Tracked per-compilation, per-package facade
  tables shadow classpath facades inside `vlie_def::classpath_facades`
  only when the archive matches the declaring source compilation's class
  output directory, keeping independent third-party library facades
  visible across unqualified, import, and package-qualified lookups.
  Mapped arguments retain their declared vararg status and
  omitted-default count for specificity. An ambiguity diagnostic reads
  the applicable candidates of the selected level, including ordinary
  calls through a lambda receiver and constructor calls, and the typing
  path can recover through an applicable candidate. Error-typed
  effective parameters or receivers suppress the ambiguity diagnosis.
  When no candidate applies, `KotlinSelection::typed_candidate` prefers
  a mapped candidate whose argument types all matched and that failed
  solely on a declared type-parameter bound (accessible first) before
  falling back to the first mapped candidate.
- Constructors use the same Kotlin applicability check, including the
  selection of a nested class's constructors through a qualified name.
  The constructor's type parameters and class type parameters
  participate in inference. An inner-class constructor reads its
  enclosing type from the explicit receiver or the nearest implicit
  instance that supplies the inner class. The constructed type retains
  the enclosing arguments, including when its own arguments are
  inferred. Constructor candidates substitute the enclosing arguments
  into their parameters and bounds, including for constructor
  references. A bare call also considers inner constructors of a
  function literal's receiver at that receiver's level.

The scope-order and specificity contracts are exercised by
`tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_priority.kt`,
`tests/diagnostics/kotlin/06-resolution/UnresolvedReference_receiver_tower.kt`,
`tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review.kt`,
and
`tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_implicit_dispatch_extension_property_call.kt`
(REQ-7341).
`UnresolvedReference_nullable_java_generic_call_chain_direct.kt`,
`UnresolvedReference_nullable_java_generic_call_chain_finally.kt`, and
`UnresolvedReference_explicit_java_generic_overload_keeps_receiver.kt`
in the same theme exercise explicit type-argument applicability and the
resulting extension receiver (REQ-7341, REQ-9716).
`UnresolvedReferenceWrongReceiver_invariant_inner_extension_call_chain.kt`
and
`UnresolvedReferenceWrongReceiver_invariant_inner_extension_receivers.kt`
exercise bounded overload selection, inner and enclosing type arguments,
explicit and implicit inner construction, member and local-class
extensions, and genuine receiver mismatches.
`ExplicitReceiverIgnoresEnclosingJavaMember.kt` and
`ExplicitReceiverIgnoresEnclosingJavaOverload.kt` cover the extension
search past enclosing class-file methods and preserve calls on the
actual dispatch receiver (REQ-9716).

`tests/diagnostics/kotlin/06-resolution/CompanionExtensionOnClassName.kt`
and `CompanionExtensionOnClassNameBinary.kt` cover companion extension
lookup from source and classpath, including a named companion, omitted
default arguments, generic callback attribution, and incompatible
instance receivers (REQ-9716, REQ-9948).

`ExplicitReceiverIgnoresEnclosingValues.kt` covers ordinary enclosing
values, enum constants, and eligible extension-function values;
`ExplicitReceiverIgnoresEnclosingBuiltin.kt` covers a nullable function
receiver in a compilation without a standard library (REQ-9716).
`tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_local-receiver-function-values.kt`,
`InapplicableCandidate_implicit-receiver-function-value-tower.kt`, and
`InapplicableCandidate_implicit-receiver-function-value-errors.kt`
exercise implicit and named receiver-function values, callback
attribution, scope priority and receiver and argument errors (REQ-7341,
REQ-9716).
`OverloadResolutionAmbiguity_explicit_java_generic_callback.kt` and
`OverloadResolutionAmbiguity_explicit_generic_callback_tower.kt`
exercise callback attribution across Java overloads, receiver and
bare-call scope levels, and constructors.
`KtorEmbeddedServerReceiverIsClean.kt`,
`KtorParametersBuilderReceiverIsClean.kt`,
`KtorRouteHandlerReceiverIsClean.kt`, and
`KtorTestApplicationReceiverIsClean.kt` in the same resolution theme
exercise Kotlin library metadata for generic factory, companion builder,
overloaded extension, and inherited member callbacks. They cover nested
and labeled receiver scopes, suspend function types with ordinary
parameters, and calls through the declared receivers (REQ-7341,
REQ-9716). `tests/crates/vlie-testsuite/tests/it/ktor_dsl_receivers.rs`
also checks the inferred receiver types and labels, and that every call
resolves. It exercises the common compilation view with a standalone
metadata klib and a composite metadata archive, where hidden-deprecated
overloads are excluded by fragment reconciliation (`SPC-0730`).
`tests/layers/types/kotlin/ImplicitDispatchExtensionPropertyCall.kt`
records the result types of explicit and implicit property calls and
competing candidates. The dispatch-tower diagnostics and type golds
`UnresolvedReferenceWrongReceiver_extension_property_dispatch_tower.kt`
and `ExtensionPropertyDispatchTower.kt` also cover generic dispatch
receivers, body classes, local extension values, and invocation
applicability.
`tests/layers/types/kotlin/CallTowerLibrarySpecificity.kt` and the
`comparable_extrema_choose_fixed_library_overloads` inference test check
the inferred result and chosen fixed overload of generic library
extrema.
`tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_over_sam.kt`
and `tests/layers/types/kotlin/FunctionOverSam.kt` cover a generic
function-type overload competing with a Java SAM overload and the return
types of the selected calls.
`tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_callable-references-adapt-to-the-expected-type.kt`
checks successful adaptation and the declared reflective signatures of
failed matches, including a vararg reference whose declared parameter is
an array.
`tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_literals-beside-a-reference-take-its-parameter-type.kt`
checks literal types constrained by neighboring callable references.
`tests/diagnostics/kotlin/06-resolution/BoundedFunctionTypeParameterOverloadIsClean.kt`,
`tests/diagnostics/kotlin/06-resolution/ConcreteSamCallbackOverloadIsClean.kt`,
`tests/diagnostics/kotlin/06-resolution/ConcreteHandlerSpecOverloadIsClean.kt`,
`tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecBinaryOverloadIsClean.kt`,
`tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecAmbiguityIsFlagged.kt`,
and
`tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecBinaryAmbiguityIsFlagged.kt`
verify that concrete Java SAM objects and generic handler specs select
their matching overloads over generic function-type and service
overloads on explicit and implicit receivers across source and
class-file declarations, that classes implementing `FunctionN`, type
parameters bounded by them, and arity-distinct function types select
cleanly, and that genuinely ambiguous dual-interface arguments still
report `K06008` in both source and class-file declarations.
`tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_review.kt`
and `tests/layers/types/kotlin/SamPriorityReview.kt` verify Java
declarations and overrides, member extensions, Kotlin fun interfaces,
competing SAM overloads and declaration order.
`tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_generic_override.kt`
and `tests/layers/types/kotlin/SamPriorityGenericOverride.kt` verify the
Java override exemption when inherited generic parameters specialize to
Kotlin primitive or reference types.
`tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_sum-of-callback-inputs.kt`
and `tests/layers/types/kotlin/SumOfCallbackInputs.kt` verify common
callback input types and independently inferred results of library
extension overloads.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
