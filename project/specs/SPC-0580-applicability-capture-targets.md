---
id: SPC-0580
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2430,
    REQ-2431,
    REQ-2432,
    REQ-2433,
    REQ-2434,
    REQ-2435,
    REQ-2436,
    REQ-2437,
    REQ-2438,
    REQ-2439,
    REQ-2440,
    REQ-2441,
    REQ-2442,
    REQ-2443,
    REQ-2444,
    REQ-2445,
    REQ-2446,
    REQ-2450,
    REQ-5731,
    REQ-2452,
    REQ-2454,
    REQ-2455,
    REQ-2456,
    REQ-2457,
    REQ-2458,
    REQ-2459,
    REQ-2460,
    REQ-2461,
    REQ-2463,
    REQ-2464,
    REQ-2465,
    REQ-9736,
    REQ-5829,
    REQ-5830,
    REQ-5831,
    REQ-5832,
    REQ-5833,
    REQ-5834,
    REQ-5835,
    REQ-5836,
    REQ-5837,
    REQ-5838,
    REQ-5839,
    REQ-5840,
    REQ-5841,
    REQ-5842,
    REQ-5843,
    REQ-5868,
    REQ-5871,
    REQ-5872,
    REQ-5887,
  ]
---

# Applicability, capture, and target typing in constraint inference

## Status

| Property                 | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state     | **Implemented** (Java JLS §15.12.2, §18.5, and §5.1.10 pipeline; Kotlin postponed-atom completion and scope-level candidate resolution)                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Owning crate and modules | `vlie-inference-overload-applicability`: `candidate_constraints.rs`, `overload_selection.rs`, `call_constraints/`, `functional_descriptors.rs`, `callable_reference_signatures.rs`, `member_type_lookup.rs`; `vlie-inference-constraints-java`: `capture_bound.rs`; `vlie-inference-call-completion`: `java_invocation_completion.rs`, `kotlin_call_postponed.rs`, `invocation_and_lambda_attribution.rs`; `vlie-inference-call-selection`: `kotlin_call_selection.rs`; `vlie-inference-context`: `state/`, `utils/captures.rs`, `context/`; `vlie-inference-bodies`: `entry.rs`, `worklist_walk.rs`, `expr/` |

Java phased applicability, most-specific selection, origin-independent
`Candidate` modeling, JLS §5.1.10 capture conversion
(`TypeKind::Captured` and `capture_java_type`), JLS §18.5.2 joint
invocation checking (`vlie-inference-call-completion`,
`java_invocation_completion.rs`), and poly target-type framing run on
the shared constraint engine (`SPC-0570`).

## Scope

This specification owns the rules around a generic or overloaded call
solved by `SPC-0570`: JLS §15.12.2 phase ordering and applicability,
most-specific selection, type-variable reduction, method type-parameter
ownership, implicit-self parameterization, JLS §5.1.10 capture
conversion, deferred poly expressions and nested generic invocations,
block-lambda returns, target-type framing, and array nullability. It is
a child of `SPC-0570`.

## Boundary

- Candidate sets come from name resolution and member lookup
  (`SPC-0550`); base subtyping comes from `SubtypeChecker` (`SPC-0510`).
- Expected-type, return-target, and yield-target frames are managed by
  the body walker (`vlie-inference-bodies`, `entry.rs`,
  `worklist_walk.rs`, `expr/`) and `vlie-inference-context`.
- Constraint solving itself runs through
  `vlie-inference-overload-applicability/src/call_constraints/mod.rs`
  into `vlie-inference-constraints` (`SPC-0570`).

## Behaviour

### Phased overload applicability (JLS §15.12.2)

For a Java call, `vlie-inference-overload-applicability`
(`overload_selection.rs`) runs applicability per phase and stops at the
first phase with at least one applicable candidate (`REQ-2430`). Call
sites select once through `CallSelection`
(`vlie-inference-context/src/state/candidates.rs`), while
`overload_selection.rs::select_best_candidate` serves method-reference
declaration search and returns `Option<ResolvedName<'db>>` (`REQ-2431`).
Non-function resolutions (`Local`, `Captured`, `Type`, `Package`) return
immediately without overload selection; top-level functions participate
in overload selection alongside members.

| Phase                           | Invocation shape                            | Candidates                               | Argument check                                                         |
| ------------------------------- | ------------------------------------------- | ---------------------------------------- | ---------------------------------------------------------------------- |
| 1 — strict (§15.12.2.2)         | Fixed arity (`k = n`)                       | All candidates (`T...` treated as `T[]`) | No boxing/unboxing; subtyping and primitive widening only (`REQ-2432`) |
| 2 — loose (§15.12.2.3)          | Fixed arity (`k = n`)                       | All candidates                           | Loose invocation conversion (boxing allowed)                           |
| 3 — variable arity (§15.12.2.4) | `k >= n - 1`, tail expanded to element type | Variable-arity candidates only           | Loose invocation conversion                                            |

- An ordinary Java variable-arity method competes in phases 1 and 2 when
  a single array is passed in the varargs slot (`of(arr)` sees both
  `of(T)` and `of(T...)`), expanding its tail only in phase 3
  (`REQ-2433`). The fixed-arity check rejects a single array argument
  with fewer known array dimensions than the array parameter, even when
  the element type is still being inferred. No ad-hoc fixed-arity
  preference is imposed (`REQ-2434`). A method reference to a
  variable-arity method admits an arity only when every required
  non-varargs parameter can be supplied; an unbound instance reference
  also requires a receiver parameter.
- Kotlin selection checks a vararg parameter using its element type
  under the same applicability rule as fixed-arity candidates
  (`REQ-2435`, SPC-0550).
- For scope-resolved Kotlin candidates with known parameter shapes, the
  call maps supplied arguments to their value parameters before
  applicability checks (`SPC-0550`). If the declaration has a vararg,
  the mapped types account for its arguments individually and the
  candidate retains variable arity for specificity. A generic extension
  receiver contributes constraints even if no value parameter contains
  the declaration's type parameters.

### Signature-polymorphic calls (JLS §15.12.3)

Variable-arity `MethodHandle` and `VarHandle` methods marked by
`DeclProvider::member_polymorphic_signature` (`SPC-0720`) accept zero or
more standalone arguments in the strict phase (a non-varargs method
matching `is_signature_polymorphic` keeps ordinary `Object[]` parameter
checking while still adapting its result once selected). Each argument
supplies its own parameter, including primitives and `null`. No varargs
array is created and neither `J11008` nor `J09016` applies. Any open
poly argument (a generic invocation, a diamond creation, or a
conditional or switch holding one) is finalized against
`java.lang.Object` so its resolved type is recorded rather than staying
open. A `void` argument reports `J01072`. A lambda or method reference
without a functional target reports `J11004` at the invocation
(`REQ-2433`, `REQ-4653`).

Only a declared `java.lang.Object` result adapts. An expression
statement gives the invocation `void`: Java lowering records every
statement expression in `Body::statement_exprs`, including an unbraced
`if`, `else` or loop body, a `for` initializer and update, and a switch
statement rule's expression, and not a switch expression rule's or a
conditional operand. A direct cast, including one around a parenthesized
call, gives it the erasure of the cast type. Every other context retains
`Object`, including assignments and returns. These contexts are separate
from generic inference targets (`REQ-2456`). A parameterized cast can
still report `J09012`. A declared `boolean` or `void` result remains
fixed.

### Candidate representation and applicability checking

- **Uniform `Candidate`
  (`vlie-inference-context/src/state/candidates.rs`, built by
  `vlie-inference-overload-applicability/src/candidate_constraints.rs`)**:
  Built once per potentially applicable method, constructor, or
  top-level function regardless of origin—Java source, bytecode class
  files, Kotlin declarations via JVM projection (including Kotlin
  file-facade top-level functions, which enter Java calls as ordinary
  `Candidate`s with extension receivers prepended as parameter 0), and
  local or anonymous classes (`DeclOrigin::Local`/`Anonymous`,
  `Scope::Body`). Materializing one `Candidate` value from
  `DeclProvider` (`declared_signature`) avoids drift across parallel
  bytecode rules (varargs flags, generic detection,
  capture-before-substitution, target typing, and
  `J10002`/`J10003`/`J11003` reporting) and prevents origin quirks from
  leaking through a trait, so a call gets the same verdict whatever the
  origin of its method (`REQ-5843`). One difference is javac's own and
  stays: a diamond gives the `throws` bound to a class type parameter
  that a member throws only when the compilation reads the class from a
  class file (`class_file_thrown_params`, `SPC-0570`, `REQ-5888`),
  because javac's class reader marks that variable and its source reader
  doesn't. Any other class-file signature shape or origin discrepancy
  (such as bridge or vararg flags) is resolved in `Candidate`
  construction and `DeclProvider` rather than in separate selection,
  inference, or checking paths. Class-file signatures are memoized per
  `ClassViewKey` in the declaration queries, so `Candidate` construction
  costs one receiver substitution per potentially applicable overload.
  Local and anonymous classes remain body-scoped (with no global
  `DeclProvider` entry, preserving the Salsa query boundary), with
  `declared_methods_named` enumerating them via
  `vlie_hir_queries::local_or_anon_methods` and feeding them into
  `Candidate::of`. `Candidate` holds `name`, `method_name`,
  `type_params` (`OwnTypeParams`), receiver-substituted `params` and
  `result`, `varargs`, `throws`/`thrown`, `accessible`, `is_abstract`,
  `cls_subst`, `kotlin_mapping`, `type_arg_fit`, `dispatch`,
  `called_on`, and `extended`. Java applicability, specificity,
  invocation inference, explicit type-argument checks, and the check
  phase read `Candidate` (`REQ-5843`). Kotlin selection reads the
  signature and its declaration metadata through `KotlinCandidate`
  (SPC-0550).
- **Pre-selection argument classification
  (`vlie-inference-receiver-lookup/src/overload_inputs.rs`,
  `vlie-inference-overload-applicability/src/overload_selection.rs`)**:
  Takes `&InferenceContext` and writes no expression types or
  diagnostics, so speculative applicability solves cannot leak
  provisional types or inference variables into `InferenceResult`.
  Before selecting a Java overload, each argument is classified by form
  alone (`REQ-5829`): standalone expression, implicitly typed lambda
  (`value_ok`/`void_ok`/arity), explicitly typed lambda (attributed with
  its declared parameter types), exact or inexact method reference
  (`ReferenceSite`), open `NestedCall` (generic invocation or diamond),
  or conditional/`switch` split into its result leaves (`split_leaves`).
  No candidate's parameter type is pushed onto an argument before a
  method is chosen.
- **Per-candidate applicability
  (`vlie-inference-overload-applicability`, `overload_selection.rs`,
  `call_constraints/mod.rs`)**:
- Per-candidate applicability checks take `&InferenceContext` and write
  no expression types or diagnostics. Applicability checks of open
  nested generic invocations against proper formals are memoized for the
  duration of the body's inference in `ctx.formal_fits` keyed by
  `(arg: ExprId, formal: Type, phase: u8)` (invalidated if `arg` is
  re-typed), so fluent chains are checked once per distinct formal
  rather than re-checked for every enclosing overload.
- Potential applicability (JLS §15.12.2.1): lambdas and method
  references match only functional-interface parameters with compatible
  arity and value/void compatibility (`REQ-2436`). Functional-interface
  detection (`functional_descriptors.rs`, `subtype_checker`) follows JLS
  §9.8, ignoring abstract methods overriding public `Object` methods
  (`REQ-2437`).
- Parameters mentioning no candidate type parameter check directly via
  `SubtypeChecker` (strict in phase 1, loose thereafter).
- Generic candidates build a fresh `Problem` solved via
  `solve_for_applicability` (`CompletionMode::Applicability`,
  `capture_star_arguments = true`, `Minimize::ToReturn`). Explicitly
  typed lambdas, exact method references, and poly conditional/`switch`
  leaves add JLS §18.2.1 constraints per result (`REQ-5872`). Nested
  generic calls and diamonds join via `JoinedKind::Call` minimized to
  their return-reachable variables (`REQ-5830`).
- Null-to-primitive rejection (`REQ-2460`) is enforced uniformly in
  `SubtypeChecker` Rule 3 and Assignability Step 5 (`SPC-0510`) using
  `Type::java_null_type` (`Never + Unknown`, `SPC-0500`), covering both
  non-generic overload applicability (`overload_selection.rs`) and
  `reduce_ground` (`vlie-inference-constraints-java/src/reduction.rs`).
  An argument whose declared type directly extends a type parameter's
  bound satisfies it (`REQ-2463`).
- Speculative per-candidate and per-argument work checks Salsa revision
  cancellation (`unwind_if_revision_cancelled`).

### Most-specific selection (JLS §15.12.2.5)

- `m1` is more specific than `m2` when each parameter type of `m1`
  (expanded in phase 3) is more specific than `m2`'s. When `m2` is
  generic, `solve_as_subtyping` (`Rel::Subtype`,
  `uncaptured_wildcards = true`, `CompletionMode::Full`) tests JLS
  §18.5.4 with `m1`'s type parameters kept rigid (`REQ-2438`).
- The functional-interface specificity clause compares only explicitly
  typed lambdas and exact method references; implicitly typed lambdas
  and inexact references compare only by parameter subtyping, reporting
  `J11006` on unrelated functional interfaces (`REQ-5841`).
- Multiple maximally specific candidates collapse only when
  override-equivalent by JLS §8.4.2 / §8.4.4 (after receiver
  substitution): an overriding or hiding subtype method wins (an
  interface method never overrides a class method), a single
  non-abstract method wins, or several abstract methods merge
  (`mergeAbstracts`) when all tied abstract methods share one declared
  parameter erasure (so, for example, `I<String>.m(T)` and `J.m(String)`
  remain ambiguous) and one is a subsignature of all others with a more
  specific return type (checking `ReturnCheck::Subtype` before
  `ReturnCheck::Substitutable`); otherwise `J11006` is reported
  (`REQ-5842`).
- The `J11006` `unknown_input` `Error`-suppression guard (`REQ-4657`)
  excludes lambda and method-reference arguments (which carry shapes
  rather than standalone types) while remaining in force for genuinely
  erroneous non-functional arguments and parameters.

### Type variables, parameter ownership, and shared overload resolution

- **Type variables in reduction (JLS §18.2.3)**: A rigid type variable
  on the left of `S <: T` (where `T` is neither a variable nor proper)
  reduces through its declared upper bounds with their type arguments,
  for both source and class-file owners. `declared_bounds` resolves
  binary signature bounds in the reading class view with the method's
  own type variables and those of its declaring class copy. The same
  reader supplies Kotlin multi-bound reduction, unchecked conversion,
  and member lookup. An unbounded type variable has only `Object` as
  supertype (`U <: T[]` and `U <: Foo<α>` reduce to `false`,
  `REQ-2439`). Reduction abstains only when a type fact is missing
  (`Error`), letting nominal subtyping decide otherwise (`REQ-2440`).
- **Method type-parameter ownership**:
- Method, constructor, function, and generic property type parameters
  are owned by location-keyed `DeclOrigin`s (`MethodTypeParams`,
  `BytecodeMethodTypeParams`, and `InnerMethodTypeParams` for local and
  anonymous classes, `REQ-2441`). Because Salsa interns `TypeId` on
  `(origin, fqn)`, location-keyed origins keep unrelated same-named
  declarations distinct and allow `type_decl` to answer their bounds;
  flattening `(file, top_level, nesting, member_index)` into
  `DeclOrigin::MethodTypeParams` avoids a `vlie-salsa` to
  `vlie-hir-queries` dependency, mirroring `Anonymous` and `Local`.
- `vlie_declaration_index::method_type_param_owner` and
  `vlie_declaration_index::method_type_param_owner_in_view` (for source,
  facade, and bytecode classes),
  `vlie_hir_queries::method_type_param_owner` and
  `vlie_hir_queries::method_type_param_owner_in_view` (validating local
  and anonymous members via `local_or_anon_members` above
  `vlie-declaration-index` before calling
  `vlie_declaration_index::inner_method_type_param_owner`),
  `vlie-inference-type-lookup`
  (`body_scope_type_lookup.rs::own_type_param_owner`), and
  `vlie-inference-type-attribution`
  (`member_type_projection.rs::declaring_method_type_param_owner`) all
  validate the member slot and kind (`Method`, `Constructor`, or
  `Property`) against the underlying declaration, derive the canonical
  declaration name from it, return `Option<TypeId>`, and never mint a
  `DeclOrigin::Error` owner: when a declaration or member slot is
  missing or refers to a field, callers route to ordinary unresolved
  recovery. Kotlin source file facades map uniformly in both `Declared`
  and `Jvm` views to `DeclOrigin::MethodTypeParams` at
  `(ItemLoc::top_level(item_index), 0)`, matching
  `source_method_type_param_owner`, and JVM-projected `@JvmName` methods
  and generic property accessors resolve back to their canonical Kotlin
  source declaration name so caller and body owners match across Java
  and Kotlin.
- Both `vlie_hir_queries::method_type_param_owner` (callers) and
  `vlie-inference-type-lookup`
  (`body_scope_type_lookup.rs::own_type_param_owner`) (body walk) mint
  the same
  `DeclOrigin::InnerMethodTypeParams { class_origin, member_index }` for
  Java local/anonymous classes and Kotlin local classes/object
  expressions by mapping `InnerMember::Method`, `InnerMember::Property`,
  and `InnerMember::Accessor` to the collector's `member_index` via
  `vlie_hir_queries::inner_method_member` (matching the same-numbered
  document-order declaration of matching name and kind, accounting for
  Kotlin primary-constructor `val`/`var` properties via
  `vlie_item_tree::kotlin_primary_constructor_property_names`, and
  relying on synthesized members being appended after declared ones).
- Inside inner and member signatures, `resolve_signature_type_ref`
  enforces `own > class_scope > enclosing` precedence for both named and
  type-variable references, keeping an enclosing class's type parameters
  in enclosing scope so a local or inner class's same-named type
  parameter shadows it in a non-generic inner method. Inside bodies,
  `resolve_type_ref_in_body_scope` and `collect_rigid_type_param_owners`
  walk the same declaration-backed scope chain across inner methods,
  constructors, and generic properties/accessors (including enclosing
  generic property getters around nested local classes and object
  expressions). Compound types written in local and anonymous class
  bodies, including inside lambdas, use the innermost lexical class to
  resolve enclosing-instance arguments of their member types. Typed
  array creations and initializers and parameterized class creations use
  this same written-type resolver. Local class diamond constructors and
  constructor references resolve parameter types through member
  signature scope and class bounds through header scope before applying
  inferred substitutions.
- `MethodTypeParamsDecl` (covering top-level functions and properties as
  well as class methods, constructors, and generic properties) and
  `BytecodeMethodTypeParamsDecl` serve
  `vlie_declaration_index::type_decl` (with `TypeDecl` equality
  comparing `type_index` and the declaration kind structurally, so a
  bound edit changes the value and invalidates its readers). Because
  `vlie-declaration-index` sits below `vlie-hir-queries` and `type_decl`
  returns `ErrorDecl` for body-declared origins, all bound consumers
  (`SubtypeChecker`, `member_parameters::erasure`,
  `constraints::reduce_type_variable`, and the call constraint engine)
  read bounds through `declared_bounds::type_param_bound_classes` and
  `type_param_bound_siblings` (routing `Local` and
  `InnerMethodTypeParams` through `declared_bounds_as_written`, which
  resolves inner-member bounds via
  `vlie_hir_queries::inner_method_type_params` and
  `supertypes::body_class_signature_name`, and all other origins through
  `type_decl`). `declared_bounds_as_written` resolves source and
  class-file upper bounds with their type arguments intact. Binary
  bounds use `resolve_classfile_type_ref` in the reading class view; a
  method's variables resolve ahead of the enclosing class variables of
  the exact archive copy that declares the method. Java and Kotlin
  consumers share this bound reader.
  `declared_bounds::function_type_params` routes top-level generic
  functions and properties through slot 0 alongside class and inner
  members and returns `None` when a body declares no type parameters.
  `InnerMethodTypeParams` exists because `ItemTree` does not index local
  and anonymous classes directly.
- Callee placeholders are substituted only in callee parameter, return,
  and bound types—never in argument types (`REQ-2442`), so a
  self-recursive bounded generic call preserves the caller's rigid type
  on both its arguments and its result.
- Raw-receiver invocation erasure
  (`vlie-inference-candidate-preparation`:
  `candidate_preparation.rs::erased_invocation_type`,
  `candidate_diagnostics.rs::erased_member_return`) and member return
  lookup (`vlie-inference-overload-applicability`:
  `member_type_lookup.rs::member_type_from_index`,
  `candidate_constraints.rs::declared_method_return` across source,
  bytecode, and local/anonymous owners) resolve a generic method's own
  type parameters under its method type-parameter owner ahead of the
  declaring class's type parameters, so a shadowing method type
  parameter erases to its own leftmost bound rather than the class's
  (JLS §4.8, §6.4.1).
- **One overload implementation**: Call selection
  (`select_best_candidate`), ambiguity checks (`J11006`, `K06008`),
  receiver member lookup, and method-reference compile-time declaration
  search (`ReferenceSiteOps::declaration` in
  `vlie-inference-overload-applicability/src/callable_reference_signatures.rs`)
  all share the same phased `Candidate` search (`REQ-2443`, `REQ-5843`).
  Java signature comparison, Kotlin override comparison, and member type
  adaptation use the same positional declaration-variable renaming
  operation (SPC-0500).
- **`ReferenceSite`
  (`vlie-inference-context/src/state/references.rs`)**: Computed once
  per method reference during body inference and stored in
  `InferenceContext::reference_sites` (body-local rather than a Salsa
  query, avoiding expression or `rowan` keys across query boundaries).
  `method_ref_is_exact`, `exact_method_ref_params`,
  `exact_method_ref_result`, `exact_method_ref_function_type`,
  `method_ref_admits_arity`, and `check_method_ref_declaration` all read
  this single site so access checks, receiver substitution, and
  raw-search parameterization cannot drift. `ReferenceSite` caches only
  candidate-independent facts—members accessible from the caller's class
  and package context (never the unnamed package `""`, `REQ-5837`),
  arities, and exactness evaluated after substituting the receiver's or
  qualifier's captured type arguments (`REQ-5838`)—while
  `ReferenceSite::declaration(ctx, &params) -> Declaration::{Found, Missing, Ambiguous}`
  runs the JLS §15.13.1 search on demand per function type so nothing
  candidate-dependent leaks across overload candidates. For a
  type-qualified reference, the first search checks all parameters
  (`params`), and the second search runs only when the first parameter
  is a non-primitive subtype of the qualifier's class
  (`second_search_runs`, keeping
  `IntFunction<String> = Integer::toString` unambiguous), substituting
  `first_param`'s parameterization of a raw qualifier
  (`second_search_type`, `REQ-5839`). The search reads the function
  type's parameters as proper types, so `second_search_runs`
  (`proper_may_be_subclass_of`) decides a type variable rigid in the
  body through each of its declared bounds as written
  (`declared_bounds_as_written`), or through `Object` when it declares
  none (JLS 4.4), a capture through its upper bound and an intersection
  through any of its components (JLS 4.10.2, `REQ-5887`). A bound that
  resolves to nothing, such as a local class's bound naming a local
  class (itself included) or the enclosing method's type variable, or a
  class no import provides, rules nothing out, and neither does a type
  variable whose declaration can't be read: `Objects::equals` waiting in
  `fn2(Objects::equals)` for `<A, B, C> Fn2<A, B, C> fn2(Fn2<A, B, C>)`,
  with `A` resolved to an unbounded `S` or to a capture of `?`, finds
  only the static `equals(Object, Object)`, because `S` is no `Objects`,
  and its `boolean` result bounds `C`. A first parameter that names a
  variable inference still decides is not ruled out
  (`may_be_subclass_of`), and overload applicability of an exact
  reference (`exact_method_ref_meets`) reads `may_be_subclass_of` alone,
  because a candidate's uninstantiated type parameters share their owner
  with the body's own in a recursive call. Returning two maximally
  specific methods in either search (`search_is_ambiguous`) or matching
  both searches without a unique static-only or instance-only winner
  (for example, `Function<Integer, String> = Integer::toString`) yields
  `Declaration::Ambiguous` and reports `J08045`
  (`MethodReferenceAmbiguous`).
- A type variable or intersection contributes one candidate set across
  its bounds. Exactness, arity, and accessibility use that set. The
  phased searches compare applicable methods across bounds, including
  override-equivalent declarations. An ambiguous search supplies no
  declaration through arity recovery.
- **Inherited and body-scoped members**: Inherited members on top-level,
  member, local, and anonymous classes substitute supertype arguments
  uniformly (`REQ-5868`). `Scope::Body` member signatures resolve a
  generic method's own type parameters first and then fall back to
  `body_class_signature_name` (the local class's own type parameters and
  members, sibling local classes, and captured enclosing type
  variables). The shared body-class member signature resolver supplies
  its lexical class to enclosing-instance type resolution for
  unqualified inner-class names, including within generic method
  parameters, bounds and returns. Shared receiver substitution
  (`substitute_type_params`) replaces only type parameters owned by the
  declaring class `owner`, leaving captured enclosing method and class
  type parameters untouched.
- **Members of an inner class**: A class file's member resolves a type
  variable that is neither its own nor its class's as one of a class
  around it (`class_type_variable`), also when its class declares no
  type parameter. `Candidate::of` then reads the parameter types, the
  return type, the type parameters' bounds and the thrown types through
  the receiver's enclosing type and, for an inherited member, through
  the enclosing type its supertype has (`substitute_enclosing`,
  `REQ-5889`).
- **Implicit-self calls (JLS §15.12.1)**:
  `implicit_self_type_args_for_owner` walks `parameterized_supertypes`
  from the enclosing class's identity instantiation and supplies
  receiver arguments for both overload selection (`Site::ImplicitSelf`)
  and generic resolution (`REQ-2444`).

### Capture conversion (JLS §5.1.10)

A raw bound can satisfy a parameterized method bound by unchecked
conversion (JLS §5.1.9). This includes a target whose arguments are all
unbounded wildcards. Such a target is reifiable and produces no
unchecked warning. A type variable reaches such a bound through its
declared bounds and, transitively, through each type variable those
bounds name, each variable read once: a `D` for
`<C extends Comparable, D extends C>` meets `Comparable<?>`, while an
`E extends R` for `R extends Runnable` does not.

Capture conversion is implemented using
`TypeKind::Captured { owner, index, upper, lower, site, siblings }`
(`vlie-type-model`, `SPC-0500`) and `capture_java_type`
(`vlie-inference-context/src/utils/captures.rs`,
`capture_at_expression`):

- `TypeKind::Captured` values are strictly body-local inference
  artifacts and are never stored in a declaration signature or allowed
  to cross a Salsa query boundary.
- Each top-level wildcard argument on a Java `Applied` type becomes a
  fresh `TypeKind::Captured` tagged with its positional `CaptureSite`
  (`Expression(u32)` for expression values, or invocation-local sites
  for receivers, arguments, method reference results, and capture-bound
  resolutions, `REQ-9736`).
- `? extends T` meets `T` with the parameter's declared bound in one
  flat intersection (`meet_wildcard_bounds`, `flatten_upper_bounds`);
  `? super L` takes the declared bound as upper and `L` as lower
  (collapsing to `upper` when `lower == upper`, e.g., `? super Object`
  -> `Object`); `?` takes the declared bound
  (`star_capture_bound_in_mode`, forming an intersection for multi-bound
  parameters). All fresh captures replace the parameters in every
  declared bound at once, whatever order the parameters are declared in
  and however they bound each other: `Show<?, ?>` for
  `<S extends Shape<S, P>, P extends Para<S, P, ? extends Run>>`
  captures `S` below `Shape<CAP_S, CAP_P>` and `P` below
  `Para<CAP_S, CAP_P, ? extends Run>`. Each bound is read with a
  placeholder for every wildcard argument, and `Type::capture_group`
  makes the captures from these bounds. A capture whose two bounds are
  one type is that type. As in javac's `Types.capture`, this is decided
  for one parameter after another:
  `Later<? super Object, ? super Object>` for `<A, B extends A>`
  captures to `Later<Object, Object>`, because `B` reads `Object` for
  `A`, while for `<B extends A, A>` the capture of `B` is bounded by the
  capture of `A` and stays a capture. A capture is one interned type
  whichever bound it is read through, so a diamond or a generic method
  whose parameters bound each other the same way takes these captures.
- The meet compares the two bounds (`narrower_bound`), the other
  captures of the conversion in place of their placeholders and bounded
  by both of theirs, with a subtype checker that holds rigid every type
  variable in scope at the capture and the captured class's own
  self-placeholders. The narrower bound wins, and bounds related neither
  way form their intersection: `? extends T` for `<T extends Node>`
  against a declared `Node` is `T`, and `? extends B` for an unbounded
  `B` is `B & Node`.
- F-bounded type parameters retain a self-placeholder
  (`Type::capture_self_placeholder`) read back as the capture by
  `Type::captured_upper` so capture conversion terminates. Because the
  placeholder is rigid in the meet, `? extends BaseStream<T, ?>` against
  the declared `BaseStream<T, CAP>` keeps the declared bound, preserving
  its self-reference.
- When a Java generic invocation returns a wildcard-parameterized type
  against its target, `vlie-inference-constraints-java`
  (`capture_bound.rs::capture_return_bound`) allocates the capture
  variables together, substitutes their sibling arguments in every
  declared bound, and incorporates those dependent and recursive
  constraints. A contradictory capture-owned bound is attributed to the
  target, independent of which bound arrived first (`SPC-0570`).
- Wildcard-parameterized receivers are captured before supertype
  substitution (`REQ-2445`), and wildcard arguments are captured before
  constraining invocation variables (`REQ-2446`).
- A Java method call on a type variable, a captured variable, or an
  intersection selects in the capture of each class type of its bound
  (javac's `Attr.visitSelect`), tagged `Expression(u32)` with the
  receiver expression. An implicitly typed lambda argument's parameter
  therefore holds a capture of the receiver expression, which the body's
  inference result keeps.
- During `retype_and_record_poly_argument` (`REQ-5687`), `close` retains
  captures carried by the candidate's target parameter
  (`keep_target_captures`).
- Diamond constructor selection (`diamond_constructor_candidates` and
  `select_diamond`) keeps the class's type parameters open alongside
  each constructor's own type parameters so constructor selection and
  applicability solve class and constructor variables jointly
  (`REQ-5688`).
- `upward_projection`
  (`vlie-inference-type-lookup/src/body_scope_type_lookup.rs`)
  implements JLS §4.10.5 upward projection for Java `var` declarations.
  `project_captures` applies the same projection to selected capture
  sites, tracking each projected F-bounded capture so direct
  type-argument self-references, and those met through the bound of a
  capture it is mutually bounded with, project to `?` (`TypeArg::Star`),
  so the capture of `?` for `T extends Builder<T>` projects to
  `Builder<?>` (`REQ-5890`), and non-argument self-references (such as
  an array element `B[]`) project to `java.lang.Object` (yielding e.g.
  `? extends Object[]`), while unprojected nested captures retain their
  own self-placeholders. A lower bound mentioning a projected capture
  yields an unbounded wildcard. Java lambda results and joined method
  reference returns retain captures throughout joint constraint solving,
  including dependent bounds and containment. `type_method_ref` and
  `finish_lambda` record the SAM type after projecting its instantiated
  arguments with `project_callback_type`. `finish_lambda` also applies
  `project_invocation_captures` to the final lambda return target, so
  wrapped calls and structured result targets can be checked without
  requiring a capture of the invocation itself. Split conditional and
  switch arguments project their instantiated formal before recording
  it. Method type arguments also project invocation-local captures
  before recording, including when a nested solve keeps the enclosing
  target's captures. Expression captures retain their identity. `close`
  projects invocation-internal captures leaving `Solution::types`.
- **Kotlin projection capture (`capture_kotlin_type`,
  `CaptureMode::Kotlin`)**: Top-level Kotlin call arguments and
  extension receivers carrying projections (`*`, `out`, `in`) are
  capture-converted in
  `call_constraints/mod.rs::capture_kotlin_argument` before constraining
  a call under `Rel::Compatible`:
  - `capture_kotlin_type` shares the projection capture machinery with
    `capture_java_type` via `CaptureMode::{Java, Kotlin}`. Unlike Java,
    Kotlin mode preserves declared-bound nullability, uses nullable
    `kotlin.Any?` as the default upper bound for unbounded Kotlin
    declarations (`star_capture_bound_in_mode`), recognizes nullable
    `kotlin.Any?` as top in `meet_with_declared_bound`, and preserves
    intersection nullability in both helpers (`Nullability::Nullable`
    when every component holds null, `Nullability::NotNull` when at
    least one component is non-null).
  - Member receiver argument substitution (`type_args_as_solved`,
    `vlie-inference-member-attribution`) selects Kotlin capture mode for
    a Kotlin declaration read in Kotlin. A star-projected unbounded
    result retains `Any?`, and a written non-null bound remains
    non-null. The same bound computation serves receiver and argument
    capture.
  - Top-level call arguments receive `CaptureSite::Argument(u16)`, while
    arguments of joined nested calls receive sequential
    `CaptureSite::JoinedArgument(u32)` identities allocated by
    `InferenceSession::next_joined_capture_site` so distinct joined
    invocations with identical projected classes never alias.
  - A dependent method type parameter bounded by a receiver parameter
    whose capture is self-typed receives that capture as its declared
    constraint. A self-typed declared bound (`is_self_typed_bound`,
    SPC-0570) supplies fixation evidence, so a method with no ordinary
    argument can infer the dependent parameter, and
    `fun <T : Self<*>> f(): T` gives `Self<*>`. Any other declared upper
    bound alone supplies no such evidence. Upward approximation of a
    recursive self-reference in a contravariant receiver keeps its star
    projection, allowing later calls to capture it again.
  - During full completion, an uninformed variable with a direct
    recursive declared class bound `C<T>` receives a fresh captured type
    when the corresponding invariant parameter of `C` is itself declared
    `T : C<T>`. Its finite self placeholder keeps the upper bound
    `C<CAP>` and every declared upper bound is checked. The capture
    supplies fixation evidence and can reach a following generic
    extension receiver through projection and capture conversion.
    Ordinary non-recursive class parameters, such as the parameter of
    `Comparable`, do not supply this evidence. (REQ-6053)
  - Inside the solver, `KotlinPolicy::approximate` approximates captured
    types by position (`SPC-0570`), and
    `call_constraints/capture_and_completion.rs::close` projects any
    surviving invocation-local capture whose upper bound is nullable
    `kotlin.Any?` to `TypeArg::Star` alongside `java.lang.Object`.

### Postponed atoms, Java check phase, and nested poly expressions

- **Java check phase
  (`vlie-inference-call-completion/src/java_invocation_completion.rs`,
  `vlie-inference-overload-applicability/src/call_constraints/mod.rs`)**:
- `InferenceContext`
  (`context/result_expressions.rs::add_poly_operands`) expands both
  `call_arguments` and `lambda_results` recursively through Java
  conditional operands and switch expression results (including block
  `yield` values) so nested generic calls and diamonds in these
  positions without a proper target stop at
  `CompletionMode::Applicability` (`REQ-2465`) and store their open
  `NestedCall` in `ctx.nested_calls` for joint solving. Variables
  bounded only from below widen to the enclosing call (`REQ-2450`),
  nested declared bounds constrain the joint solve (`REQ-5731`), and
  conflicting pinned variables report incompatible bounds (`REQ-2452`).
- `result_leaves`
  (`vlie-inference-receiver-lookup/src/overload_inputs.rs`) splits a
  conditional into its operands only where it is no numeric conditional:
  one whose operands are both numeric, a literal still at its default
  type included, is one result of their promoted type (JLS 15.25.2,
  `REQ-4501`).
- **Nested-call exclusion rules**: A nested Java generic invocation does
  not retain a `NestedCall` problem or join the enclosing call's bound
  set when: (a) its own arguments are already contradictory (it reports
  its own diagnostic rather than joining), (b) any standalone argument
  has an unknown or unresolved type (preventing unbounded variables from
  remaining unconstrained), (c) it is applicable only by an unchecked
  conversion (JLS §18.5.2.1; it completes standalone with an erased
  result), (d) its return type mentions none of its own type parameters
  or it is a non-diamond constructor creation (solved in `Full` mode
  immediately), (e) its return variable resolves eagerly per JLS
  §18.5.2.1 (`resolves_eagerly`), or (f) the enclosing formal parameter
  contains `Error`.
- **Minimization and propagated-return capture**: `join_call` minimizes
  nested contexts using `Minimize` modes (`Whole`, `ToReturn`,
  `ToCheck`, modeling javac's `InferenceContext.min`): applicability
  joins only return-reachable nested variables (`ToReturn`), the check
  phase joins return-, deferred-callback-, and `throws`-reachable
  variables (`ToCheck`), and eager-resolution testing inspects `Whole`,
  preventing unrelated nested variables from contradicting the enclosing
  solve. When a propagated nested call's return type meets the enclosing
  formal, `capture_propagated_return` captures ground wildcards (for
  example, `Collectors.toList`'s `?`) and `? super` wildcards at
  `CaptureSite::Argument(k)` while leaving improper covariant wildcards
  (`Class<? extends α>`) uncaptured so reduction matches javac's
  `Infer.generateReturnConstraints`; standalone Java lambda result
  expressions are capture-converted at `CaptureSite::Argument(k)` before
  constraining the function type's result, and generic method references
  use `capture_propagated_return` for their return type as well. The
  return type of any other method reference is captured by
  `captured_reference_result`. From Java 26 its site is `Argument(k)`.
  At a lower language level javac leaves that type uncaptured, so its
  site is `MethodReference(k)`, which makes the variable it bounds
  resolve before the target is read (JLS §18.5.2.1, `REQ-5845`). During
  `finish`, any enclosing type variable resolved to the argument's own
  `CaptureSite::Argument(k)` is replaced by `?` in the formal before
  checking the nested argument against it.
- **Method references in joint inference**:
- An exact method reference's own parameter and result types
  (`exact_method_ref_function_type`) directly constrain the enclosing
  invocation's type variables (JLS §18.2.1, `REQ-6031, REQ-6032`), so
  conflicting inputs trigger `J10002` and incompatible results trigger
  `J08001`; in `java_invocation_completion.rs::finish`, method-reference
  arguments are re-typed against the instantiated formal parameter
  (`type_method_ref`) so missing compile-time declarations report
  `J11003` (generic) or `J08010` (non-generic).
- When an inexact Java method reference in argument position elides
  explicit type arguments and denotes a generic method whose return type
  mentions one of its own type parameters (`ReferencedMethod::joins`,
  `REQ-5821`, `REQ-5825`), `infer_method_ref_combine` stores it in
  `ctx.nested_method_refs` and `java_invocation_completion.rs` joins it
  via `JoinedKind::MethodRef`. Joining introduces fresh variables with
  declared bounds for the referenced method's type parameters,
  constrains each function-type parameter (past an unbound reference's
  receiver via `actuals`) against the method's parameter, captures and
  constrains the method's return type against a non-`void` function-type
  result, and registers those constraints via
  `InferenceSession::add_stuck` on the function type's input variables
  (JLS §18.5.2.2) so `STUCK` edges schedule inputs first. A reference
  passed to a non-generic call, or whose return type names none of its
  own type parameters, solves the method's own type variables from the
  function type's parameters alone.
- **Multi-round callback attribution and check-phase completion**:
- `attribute_in_order` iteratively solves the joint context (with
  `Retry::Never`) and uses `Solution::influence`
  (`InferenceSession::reach`) to attribute waiting implicitly typed
  lambdas and inexact method references once their input variables are
  resolved (`REQ-5832`), prioritizing callbacks with no input inference
  variables first (matching javac's `argumentsAcceptable` attributing
  non-stuck callbacks in B2 before open-input callbacks whose inputs
  depend on return-target incorporation in B3). Callback output
  variables bounded from above alone wait for the callback rather than
  resolving prematurely (`REQ-5822`), and when waiting callbacks form an
  input/output cycle, `attribute_in_order` breaks the cycle by resolving
  the first waiting callback's inputs from its bounds (`Object` when
  unbounded, JLS §18.5.2.2, `REQ-5826`).
- An attributed inexact method reference whose signature has no own open
  type variables also joins through `JoinedKind::MethodRef`. Its input
  compatibility constraints wait until the SAM input variables are
  instantiated, including when a boxed input unboxes and widens to a
  primitive method parameter (JLS 5.3, 18.2.2, 18.5.2.2). Its return
  constraint informs the enclosing invocation. A directly incompatible
  input or result conversion is an argument mismatch. Conflicts between
  bounds contributed by the reference and other arguments are inference
  failures (JLS 18.3).
- Each lambda body is attributed once; explicitly typed lambdas keep
  their declared parameter types (`REQ-5833`), captures stay captured
  through input resolution (`REQ-5835`), inexact raw generic constructor
  references (`LinkedHashMap::new`) introduce fresh class type variables
  via `raw_generic_constructor_reference` (`REQ-5836`), and unchecked
  conversions are attributed per invocation (`REQ-5840`):
  - Standalone and poly-call direct arguments whose check-phase
    conversion is unchecked are recorded through `mark_if_unchecked` /
    `ctx.unchecked_checked_args`, emitting both `J09017` on the
    invocation and `J09011` on the argument.
  - Unchecked conversions discovered during constraint reduction,
    incorporation, exact method-reference checks, or lambda result
    checking (including poly-call lambda results in `finish_lambda`) are
    recorded through `mark_invocation_unchecked` /
    `ctx.unchecked_reduction_invocations`, emitting `J09017` and erasing
    the invocation's return type per JLS §15.12.2.6
    (`vlie-inference-candidate-preparation`,
    `candidate_preparation.rs`). `finish_lambda` maps each lambda result
    leaf to its enclosing invocation in `ctx.invocation_lambda_results`,
    and `vlie-inference-diagnostics/src/lint.rs` suppresses `J09011` on
    that result when the mapped invocation recorded an unchecked
    invocation or propagated its inference context into an enclosing
    generic invocation (`ctx.propagated_invocations`).
  - Joined nested invocations drain enclosing queued bounds under the
    enclosing owner before switching to their own owner IDs
    (`Solution::nested_unchecked`); a nested invocation that turns
    unchecked before propagating is marked unchecked, removed from
    `ctx.nested_calls`, and completed on its own in `Full` mode without
    a target so its instantiated return type passes through
    `candidate_preparation.rs::erased_invocation_type` before re-solving
    the enclosing call. A nested invocation that propagates cleanly
    (`ctx.propagated_invocations`) is not marked unchecked or erased by
    a callback released later during the enclosing `solve()`, while
    incorporation of released callback bounds runs under the enclosing
    owner.
- Final expression types for the invocation, nested calls and diamonds,
  and lambda bodies are recorded from the check phase rather than from
  speculative applicability solves (`REQ-5831`).
- **Kotlin postponed atoms**: Each `KotlinCandidate` has a queue of
  remaining lambda and callable-reference arguments. The ordinary
  arguments, open `NestedCall` problems, and attributed atoms contribute
  to a partial solve with the Kotlin policy before the next atom is
  attributed. An incomplete generic argument call without a ready atom
  contributes its open problem to the enclosing call, which resumes its
  pending atoms once it has their target. When no atom is ready and the
  call can't be left to an enclosing one, a lambda whose target is a
  bare type variable goes first, because it needs no input from the
  call, and else the first atom does: in
  `with(block = {}, receiver = { 1 })` the second lambda decides the
  receiver of the first.
  `vlie-inference-expression-disambiguation/src/callback_candidate_filtering.rs::partial_instantiation`
  runs `CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda)`
  via `call_constraints/mod.rs::solve_until_first_lambda` with
  `postponed_outputs` populated from callback-output-only variables and
  open nested call arguments or lambdas joined into the session,
  committing input variables while leaving non-function upper-bounded
  callback outputs open for the callback. When an expected return target
  contradicts that initial `UntilFirstLambda` solve,
  `solve_until_first_lambda` retries in `UntilFirstLambda` with
  `use_target: false` so candidate callback inputs still resolve from
  the call's receiver and plain arguments. A builder receiver or
  compound lambda value parameter can carry `BuilderReceiver` inference
  variables while its body supplies bounds across source and class-path
  builders (`buildList`, `buildMap`, `sequence`), several builder
  lambdas in one call (kept open jointly across builder lambdas via
  `pending_builder_for`), nested builders, and reverse-direction
  expected-type constraints from typed locals, assignments,
  destructuring components, callable references, and delegate
  constructors (`record_postponed_from_expected`). The selected delegate
  conventions also constrain a resolvable initializer carrying open
  variables. A delegate factory receives the selected getter's
  result-to-property relation after substitution through the actual
  factory result, preserving the covariant upper bound of a written
  property type. A typed wildcard retains its component constraint
  without declaring a binding. Local extension calls and selected
  extension properties retain the actual receiver and the formal
  receiver slot so the same reduction applies to them. Callback results
  supply lower bounds through the same collection path, with normal
  lambda tail coercion to Unit when the open result has a non-null Unit
  upper or equality bound. Each bound respects the occurrence of the
  postponed variable in the formal type: for `S <: α?`, the lower bound
  on `α` is the non-null part of `S` (`SPC-0570`). The candidate's
  stable-variable aliases translate relations between postponed
  variables, including variables of other connected calls, into
  relations between its solver variables. Selected generic PCLA calls
  contribute direct reduced bounds to the body's constraint storage. The
  proper argument bounds of an ordinary candidate participate in
  applicability against the body's existing consistent constraint
  component. A conflicting recovery candidate contributes none of its
  argument bounds. Ready independent solutions can type later body
  expressions. The outer completion incorporates all committed body
  variables, including independent components. Speculative suspension
  checkpoints the pending session's lengths and journals changed
  receiver bindings, substitutions, deferred checks and consuming
  expressions. Rejected trials restore those entries and roll back
  appended bounds. Local class constructor delegation, initializer and
  member bodies run a private attribution with the enclosing live
  lexical bindings and receiver scopes. The body-qualified variable
  namespace keeps nested call slots disjoint. Only selected child
  constraints connected to an enclosing open variable join the parent
  component. The private walk publishes neither a child query result nor
  its provisional diagnostics. An explicit receiver can be semi-fixed
  through a consistent solve of the connected component when it has a
  proper constraint. Later expression reads apply that substitution even
  through a compound value parameter. Callback-target discovery imports
  enclosing bounds before scheduling inputs. An expected return target
  containing an enclosing body variable participates in that same
  partial solve, so its earlier constraints can determine a nested
  builder's receiver. A bare callback input can depend on an enclosing
  body variable through shallow lower or equal bounds. If the completed
  input matches that body's proper lower-grounded solution, scheduling
  the selected candidate's callback publishes an equality to the
  enclosing variable. A proper upper-only solution gives the callback
  its member lookup type while the enclosing variable remains open to
  later lower bounds. The selected callback retains that variable in its
  parameter and value types, including local reads, so final type
  publication follows the enclosing solution. A sole open enclosing
  variable can itself supply a bare callback input, or be carried within
  a nominal callback input, allowing the body to forward that value into
  another invocation. Nominal callback inputs do not require fixation of
  their type arguments for member lookup. Among applicable overloads,
  common callback input shapes publish only the equality constraints and
  lookup representatives shared by those candidates. For an overload
  annotated `kotlin.OverloadResolutionByLambdaReturnType`, a lambda
  typed with common input types retains untyped integer result
  constraints. Candidate applicability checks the literal against the
  candidate result type without changing attribution. Completion of the
  selected invocation publishes the contextual integer and callback
  result types. The partial solve preserves an expected function shape
  as well: an output variable whose sole function-shaped upper bound
  contains open enclosing variables supplies that shape to a returned
  lambda. A successful fixed substitution is visible to an existing
  expected frame when a nested call completes. The selected callable
  reference of an implicit callback receiver retains its open parameter
  type and contributes its contravariant input constraint. A
  declaration's inferred-result frame leaves the call without a
  contextual expected type for no-information diagnostics.
  `resolve_generic_method` applies `K10003`–`K10005` uniformly to source
  and complete class-path callees. Callback-target discovery
  (`vlie-inference-call-completion/src/invocation_and_lambda_attribution.rs::call_candidates`
  and
  `vlie-inference-expression-disambiguation/src/callback_candidate_filtering.rs::receiver_call_candidates`)
  resolves bound members and extensions for all concrete Kotlin receiver
  kinds (including type parameters, intersections, arrays, and captures)
  while skipping unresolved error or inference-variable receivers.
  Function-value candidates preserve their implicit or written
  receiver-slot pairs for body inference. The final joint solve records
  nested instantiations alongside the retained selected declaration
  facts.

### Block-bodied lambda returns

In Java, a block lambda with multiple `return` expressions adds one
`‹e → R›` constraint per result expression (`JoinedLambda::results`)
without computing a common type across them (`REQ-5834`). A generic call
or diamond among a lambda's result expressions (including conditional
and `switch` leaves) propagates its `NestedCall` context via
`LambdaResult::Call` into the enclosing invocation's bound set, and a
`null` result expression adds no constraint.

- **Scoping and language boundary**: Return-statement collection
  (`collect_reachable_return_values` / `collect_reachable_returns`)
  stops at nested `Expr::Lambda` bodies so inner `return` statements do
  not leak into the enclosing lambda. These block-return rules are
  Java-only; Kotlin lambda literals take their result from the block
  tail expression and labeled `return@` (unlabeled `return` is
  non-local). A written Kotlin local or anonymous function block has no
  tail result expression.
- **Bare `return;` and divergence (JLS §15.27.2, §14.21)**: A block
  containing any bare `return;` stays void-compatible (`Unit`) and never
  becomes `Never`, even though `return;` cannot complete normally. A
  block with no value `return` that can complete normally is
  void-compatible (`Unit`); one with no bare `return;` that cannot
  complete normally (`throw`, infinite loop) is value-compatible and
  types as `Never` (`REQ-2454`), adding no constraint on the result type
  (`REQ-5871`). Divergence is read from the last statement's recorded
  type being `Never` (`lambda_block_divergent_type`, supplemented before
  attribution by the shared statement completion analysis). Typing a
  diverging no-return body as `Never` (and having
  `refine_sam_return_type_arg` ignore `Never`) prevents `Unit` from
  binding a callee's return-position variable to `void` (avoiding false
  `J10003`), leaving the variable to its other bounds (declared bound
  per JLS §18.1.3/§18.4 or assignment target).
- **Standalone and SAM-refinement block type
  (`lambda_block_return_value_type`)**: Outside joint invocation
  constraints (`JoinedLambda::results`), a Java block lambda's own
  recorded return type ignores `null` (`Never`) when non-null results
  exist, takes the agreed type (nullability stripped deeply, or after
  primitive boxing), and otherwise computes `jls_lub` across non-poly
  reference results.

### Target types and array nullability

- **Target framing (Java, JLS §15.12 / §18.5.2.1)**:
- `Expr::Block` pushes a `None` expected frame for its statements and
  restores the enclosing frame for a value-producing tail. The final
  statement of a written Kotlin function body also gets `None`
  (`REQ-2455`).
- Casts push `None` onto non-poly operands and push the cast type onto
  lambda or method-reference operands (`REQ-2456`, `REQ-2457`).
- `return` reads its target from the `return_target` stack (carrying the
  Java method's declared return type rather than `ctx.return_ty`,
  because `ctx.return_ty` is an inference variable unified with each
  returned value that would leak an earlier `return`'s type into later
  statement-position calls); `yield` reads from the `yield_target` stack
  (`REQ-2458`). The body-wide expected frame is retained alongside these
  stacks for constructs that read it (such as Kotlin `K10003`
  `has_expected_context` gating).
- Because `return` pushes a real declared return type onto the expected
  stack, every non-poly child expression (conditions, switch scrutinees,
  switch `when` guards, operator operands, indices, `instanceof`
  operands, non-functional cast operands, receivers and outer
  qualifiers) explicitly pushes a `None` frame (`sched_operand`,
  `REQ-2456`) so it never inherits the enclosing return or assignment
  target (for example, `return switch (mode) { ... }` does not type
  `mode` against the method's return type).
- **Target constraints and contradiction handling**:
- When a Java generic invocation's return target is `void`
  (`TypeKind::Unit`, such as an expression lambda body for a `void`
  function type, JLS §15.27.3, `REQ-5746`), `solve_with` adds no
  return-target constraint (`void_target` guard), mirroring javac's
  `ExpressionLambdaReturnContext.compatible`.
- For non-`void` targets, Java first incorporates B2 argument and
  declared-bound constraints (`sess.incorporate`): when owner `0`
  already required unchecked conversion (`sess.unchecked_conversion()`),
  `return_target` is omitted (JLS §18.5.2.1) so the invocation resolves
  from its arguments alone and erases its return type. Otherwise,
  `solve_with` clears `sess.track_unchecked` (so target-only unchecked
  conversion belongs to the enclosing assignment rather than marking the
  invocation unchecked) and adds `ret -> target` as `Rel::Compatible`
  (not `Rel::Equal`). `JavaPolicy::reduce_with` handles JLS §18.2.2
  boxing/unboxing (bullets 2–3, with primitive targets reducing to
  `Rel::Equal` against `box(target)`) and top-level raw-type unchecked
  conversion (bullets 4–5) before rewriting remaining non-function
  `Rel::Compatible` constraints to `Rel::Subtype` (yielding an upper
  bound on a bare return type variable), while every decomposition path
  through `constraints::reduce_structural` and `reduce_type_argument`
  keeps nested bare type arguments at invariant type-parameter positions
  as `Rel::Equal` and keeps `Rel::Subtype` / `Rel::Equal` strict for
  raw-to-parameterized types (`REQ-2459`). Binding the target as a
  compatibility constraint rather than equality prevents wider enclosing
  return types from pinning bare return type parameters and violating
  their declared bounds (for example,
  `<E extends Subscriber<...>> E subscribeWith(E)` returned from a
  wider-typed method).
- In invocation contexts (argument or lambda result, `retry_for` ->
  `Retry::Never`) and during `attribute_in_order`, `solve_joint` never
  retries without its target. Only assignment and return contexts use
  `Retry::WithoutTarget`: when a target contradicts an otherwise
  consistent argument solve, `solve_joint` retries without the target so
  an applicable invocation's mismatch reports once, either via
  assignment `J08001` (`target_irreducible` or capture mismatch) or
  invocation `J10002` (`target_contradicted`) (REQ-2464). If overload
  diagnosis already rejected the call, a contradictory recovery
  inference supplies an erroneous result without a second diagnostic
  (SPC-0550, SPC-1220).
- **Array nullability**: Declared Java arrays default to
  `Nullability::Unknown` (platform nullability). For a source
  declaration, `context.rs` reads the outer array nullability from the
  source declaration view's `TypeRef` (SPC-0500); dimensioned array
  creation expressions (`new T[n]`) get `Nullability::NotNull`
  (`REQ-2461`), while initialized array creation expressions
  (`new T[]{...}`) receive `Nullability::Unknown` in `Expr::ArrayNew`
  (`crates/infer/vlie-inference-bodies/src/lib.rs`) because `dimensions`
  is empty after lowering.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
