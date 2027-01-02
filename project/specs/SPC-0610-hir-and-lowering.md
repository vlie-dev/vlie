---
id: SPC-0610
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2600,
    REQ-2601,
    REQ-2602,
    REQ-2603,
    REQ-2604,
    REQ-2605,
    REQ-2606,
    REQ-2607,
    REQ-2608,
    REQ-2609,
    REQ-2610,
    REQ-2612,
    REQ-2617,
    REQ-2618,
    REQ-2619,
    REQ-2620,
    REQ-2621,
    REQ-2622,
    REQ-2623,
    REQ-2624,
    REQ-2625,
    REQ-5265,
    REQ-6885,
    REQ-6891,
    REQ-6893,
    REQ-6895,
    REQ-6897,
    REQ-6899,
    REQ-7607,
    REQ-7905,
    REQ-8137,
    REQ-8138,
    REQ-8139,
    REQ-8362,
    REQ-8366,
    REQ-8519,
    REQ-8527,
    REQ-9307,
    REQ-9313,
  ]
---

# HIR and body lowering (vlie-hir-queries)

## Status

| Aspect                                                                                                                                                                                 | State           | Owning crates / modules                                                                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Overall                                                                                                                                                                                | **Implemented** | `crates/frontend/vlie-hir-queries`                                                                                                                                |
| Shared arena HIR, `BodySourceMap`, `BodyScopes`, `InferenceResult`                                                                                                                     | Implemented     | `crates/frontend/vlie-hir-model/src/{lib,expr,stmt,pat,binding,def_id,scopes,source_map,walk}.rs`, `crates/frontend/vlie-hir-queries/src/{lib,inference,flow}.rs` |
| Java lowering (statements, expressions, patterns, JLS 6.3.1–6.3.3 scopes, switch, TWR, inner/local/anonymous classes, fields, enum constants, default constructors, annotation bodies) | Implemented     | `crates/frontend/vlie-hir-lower-java/src/lower/lower_java/`, `crates/frontend/vlie-hir-queries/src/local_anon_lookup.rs`                                          |
| Kotlin lowering (expressions, statements, destructuring, `when`, `by` delegates, class initialization bodies)                                                                          | Implemented     | `crates/frontend/vlie-hir-lower-kotlin/src/lower/lower_kotlin/`, `crates/frontend/vlie-hir-lower-kotlin/src/lower/class_init.rs`                                  |

## Scope

`vlie-hir-model` defines Vlie's language-neutral High-level Intermediate
Representation (HIR) for Java and Kotlin executable bodies (`REQ-8362`).
The Java and Kotlin lowerers perform one-way dehydration from full Rowan
CSTs (`full_cst`) and `ItemTree`s into arena-allocated `Body` values.
Using one shared HIR rather than running semantic consumers directly on
per-language CSTs avoids duplicating desugaring, name resolution, type
inference, CFG construction, and analysis across Java and Kotlin in
`vlie-name-resolution`, `vlie-inference-bodies`, `vlie-cfg-queries`,
`vlie-analysis`, and the IDE owner crates. The shared `Body` carries
single-language constructs where needed (such as Kotlin
`SafeCall`/`Elvis`/`NotNullAssert`/`when` subjects and Java
`Synchronized`/`Yield` and loop/statement metadata tables), while
language-specific diagnostics recover original CST shape via
`BodySourceMap` (`parenthesized_range`, `statement_keyword`,
`invocation_site`, `selection_site`, or `CstPtr::node_in_file`) rather
than duplicating CST syntax into HIR nodes. This unified representation
holds while shared variants outnumber per-language variants and
downstream analyses remain predominantly language-neutral.

HIR covers executable bodies—methods, constructors, initializers, Java
field initializers, Java enum constant creations, Java implicit default
constructors, annotation element values, anonymous and local class
members, Kotlin class initialization sequences, and Kotlin property
accessors—while declaration structure belongs to
`vlie-declaration-index`. `vlie-hir-model` defines `BodySourceMap`,
`BodyScopes` (defined in `crates/frontend/vlie-hir-model/src/scopes.rs`
and re-exported by `crates/frontend/vlie-name-resolution/src/scopes.rs`
to keep the crate dependency strictly one-way from
`vlie-name-resolution` to `vlie-hir-queries`, `REQ-2539`),
`DefId`/`MemberId`, the non-recursive traversal primitives (`walk.rs`).
`vlie-hir-queries` owns local and anonymous class signature lookup
(`local_anon_lookup.rs`) and the compact `InferenceResult` side-table
types populated downstream by `vlie-inference-bodies`. Lowering leaves
names, calls, field accesses, and type references unresolved as text for
`vlie-name-resolution` and `vlie-inference-bodies`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Structural flow

`vlie_hir_queries::flow::flow_skeleton` is a cached query over
`flow_plan`, which extracts control structure from the lowered body
without type payloads. A type-only edit can reuse the skeleton. Its
owned graph identifies body entry, normal completion and return,
expression and statement entries and exits, class declarations, boolean
outcomes, null branches, match tests and unmatched selectors, abrupt
jumps, callable entries and returns, and optional default arguments. A
lambda argument's creation exits before evaluation of subsequent
arguments. Its `InvokeLambda` point follows evaluation of the receiver
and all arguments, with potential entry into the callable body and
continuation from its return point. `lambda_call` identifies the owning
call, and `call_lambdas` gives the candidate invocations of each call in
structural evaluation order. The typed stage determines whether these
invocation edges run. Edges distinguish ordinary evaluation from lexical
continuation after an abrupt jump. Exceptional edges lead to catch
dispatch or leave the body. A match arm exposes its entry and the
entries of its pattern alternatives (`FlowArm::entry`,
`PatternTest::entry`). Java switch dispatch selects a label group, then
evaluates its label operands and the guard; only the guard can fail
after selecting that group. Kotlin match alternatives run in source
order. A Boolean alternative uses its distinct outcome points
(`PatternTest::boolean_test`). The typed stage can mark a match miss
edge dead, and the diagnostic stage uses the attributed edges to connect
basic blocks. A misplaced Kotlin `else` retains a rejection edge to its
following arm for recovery. A shared `finally` region has entry and
resume points keyed by its pending continuation, and `successor_context`
follows only the matching resume. A jump inside a `finally` abandons the
continuation it overrides. Each Java `yield` transfer targets its owning
switch expression, so nested switches retain separate completion routes.
Kotlin capture analysis reads this structural graph to associate closure
declarations with assignments that may execute after them, including
lexical continuations of abrupt jumps and potential exceptional exits to
catch and finally regions. The graph has no inferred types and retains
no syntax handles. Its `JumpTargets` relation identifies the owner of
each break and continue and is read by completion, inference, and the
diagnostic CFG builder. For recovery from an illegal Java break or
continue across a switch expression, the relation preserves its
enclosing target as javac's attribution does. Syntax analysis issues the
illegal jump diagnostic, and later flow analysis uses the recovery
target. The cached control instructions expose region structure through
`control`, `children`, and `controls`. Java completion reads these
instructions and applies its own reachability policy to loop tests,
switch arms and cleanup regions. The structural plan omits dangling
roots, block statements, tail expressions, and optional operands,
including defaults, catch bodies and finally clauses. A synthetic branch
or region with a dangling required operand uses the remaining lexical
children as an ordinary sequence. An abrupt jump retains its transfer
when its value is unresolved. A function literal without a body has no
invocation. Match arms with invalid addresses are omitted. A cyclic
pattern without a resolvable alternative retains its own decision point,
with both success and failure possible. Lexical jump and exception
frames derive from these same control instructions. Safe-call receiver
evaluation and candidate lambda invocation derive from instructions
reached by the lexical body walk, so unused arena entries cannot
redirect their evaluation. Synthetic bodies compute the same graph from
their own HIR: `FlowSkeleton::of_body` recovers local class
`FlowPoint::Class` nodes via an `O((B + L) log B)` sorted sweep using
`BodySourceMap::block_scope_range_in_body` (which falls back to
`BodySourceMap::switch_group_ranges` so Java colon-form switch group
`Expr::Block` nodes stay synthetic in `expr_map_back` while still
locating local classes declared inside a switch group) and matches
unmatched `Expr::NewAnonymous` creations via an `O(A + C)` exact-range
hash-map fast path followed by an `O((A + C) log^2 (A + C))` sorted
stack sweep with small-to-large `BinaryHeap` merges for strict
containment so nested anonymous creations never misattribute an inner
class to an outer one. A stale or absent forward-map expression ID
participates in the same reverse-map range recovery. Plain signatureless
Kotlin local and anonymous functions block non-local jumps just like
functions with explicit signatures. `FlowSkeleton::reachable` and
`FlowSkeleton::reachable_with_potential_exceptions` return
`Reachable { points, budget_exhausted }`:
`FlowSkeleton::reachable_using` bounds nested-`finally` state
exploration with `MAX_REACHABLE_STATES`, sets `budget_exhausted` and
drops the context-sensitive visited set upon entering the context-free
fallback, shares unchanged internal route context slices without
cloning, and guards that context against cyclic duplicate
`(clause, route)` re-entry. Callers such as Kotlin capture analysis can
inspect `budget_exhausted` to avoid reporting speculative diagnostics
from infeasible context-free `finally` routes.

### Source Kotlin contracts

`crates/frontend/vlie-hir-queries/src/contracts.rs` extracts normalized
`vlie_def::ContractEffect`s from the leading `contract { ... }` block of
a source Kotlin block-body function or property getter without requiring
a full parse for files that cannot contain a contract.

- `file_has_contract_candidate` is a per-file memoized pre-check that
  rejects non-Kotlin files and files lacking `"contract"`, then accepts
  only files that allow unqualified `contract` or mention both
  `"kotlin"` and `"contracts"` (tolerating whitespace and newlines in
  qualified `kotlin.contracts.contract` calls).
- `function_contract` decodes `returns()`, `returns(true/false/null)`,
  `returnsNotNull()`, `implies`, and `callsInPlace` (including named
  arguments and `InvocationKind`), backdating structurally across body
  edits outside the contract block. Nested `&&`/`||`/`!` condition
  decoding is capped at `MAX_CONTRACT_DEPTH` (64).
- `file_contracts` collects `function_contract` in item-tree declaration
  order over declared block-body functions, class methods, and property
  getters without descending into local or anonymous classes.
- Unqualified `contract { ... }` is disqualified whenever shadowed by a
  local binding or by a 1-arg callable declaration at the pre-resolution
  `ItemTree` level:
  - Enclosing class/object/companion methods (keeping enclosing `object`
    and `companion object` receivers in scope across non-`inner`
    intermediate classes while dropping ordinary class instance
    receivers at non-`inner` boundaries) and top-level functions named
    `contract` shadow only when `receiver_type.is_none()` and their
    parameters accept one non-primitive argument (`required <= 1`, with
    at least one parameter and a non-primitive first parameter).
  - Enclosing or top-level properties named `contract` shadow only when
    `receiver_type.is_none()` and their syntactic `type_ref` is a
    non-extension 1-arg `TypeRef::Function` (non-callable properties
    such as `val contract: String` do not shadow).
  - Enclosing nested or top-level types named `contract` shadow only
    when a `ClassKind::Class` declares a 1-arg constructor (or a
    companion `operator fun invoke` accepting 1 arg) or a
    `ClassKind::Object` declares a 1-arg `operator fun invoke`
    (interfaces, enums, annotations, and 0-arg classes do not shadow).
  - Pre-resolution HIR boundary: top-level or member
    `typealias contract` aliasing a non-primitive, non-function type and
    explicit single-name or aliased imports binding `contract` to a
    target other than `kotlin.contracts.contract` conservatively
    disqualify `import kotlin.contracts.*`, because cross-file target
    signatures are resolved downstream.

### Crate layout

| Module                                     | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `lib.rs`                                   | `Body`, `BodyWithSourceMap`, `ExprSet`, `SafeSelector`, `AnonymousClassInfo`, `LocalClassInfo`, `InnerBodies`, Salsa queries (`function_body`, `body_sites`, `decl_name_ranges`), `set_memo_capacity`, and crate re-exports.                                                                                                                                                                                                                                       |
| `function_loc.rs`                          | Salsa-interned `FunctionLoc` body address and owner/inner-step helpers (`Annotated`, `BodyOwner`, `InnerClass`, `InnerMember`, `InnerStep`).                                                                                                                                                                                                                                                                                                                       |
| `validate.rs`                              | `validate_body` structural arena-bounds and `SafeSelector` validator (`REQ-2601`, `REQ-2603`).                                                                                                                                                                                                                                                                                                                                                                     |
| `bodies.rs`                                | Body enumerators and anchor projections: `file_functions`, `file_field_initializers`, `file_annotation_bodies`, `annotation_sites`, `declared_bodies`, `class_init_property_values`, `inner_class_bodies`, `body_base_offset`, `body_offset_in_ancestor`, and `body_syntax`.                                                                                                                                                                                       |
| `call_labels.rs`                           | `Body::unannotated` and `Body::call_argument_labels` for Kotlin implicit lambda return labels; lambda unwrapping reuses the bounded annotation walk and returns no lambda for dangling targets or cycles.                                                                                                                                                                                                                                                          |
| `contracts.rs`                             | Source Kotlin `contract { ... }` block extraction (`function_contract`, `file_contracts`).                                                                                                                                                                                                                                                                                                                                                                         |
| `expr.rs`                                  | `Expr`, `ForEachOp`, `BinaryOp`, `UnaryOp`, `Literal`, `LiteralKind`, `Path`, `ClassRefTarget`, `FunctionSignature`, `MISSING_NAME`.                                                                                                                                                                                                                                                                                                                               |
| `stmt.rs`, `pat.rs`, `binding.rs`          | `Stmt`, `Pat`, `Binding`, `Label`, `MatchArm`, `CatchClause`, `AnnotationRef`.                                                                                                                                                                                                                                                                                                                                                                                     |
| `def_id.rs`                                | `DefId`, `DefKind`, `MemberId`.                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `scopes.rs`, `scope_index.rs`              | `BodyScopes`, `ScopeData`, `ScopeIdx`, `ScopeKind`, `ImplicitReceiver`, `ImplicitReceiverKind`, `PatternIntroduction`, `IntroductionRule` (re-exported by `vlie-name-resolution::scopes`), and the internal scope index.                                                                                                                                                                                                                                           |
| `source_map.rs`, `sites.rs`                | `CstPtr` (`O(depth)` range lookup returning `None` when outside root bounds), `BodySourceMap`, `BodySites`, `JavaSites`, `KotlinSites`, `ResourceClose`.                                                                                                                                                                                                                                                                                                           |
| `inference.rs`, `inference/flow.rs`        | `InferenceResult`, `InferenceExtras`, `ExprTypeMap`, `TypeRefSource`, `TypeName`, `TypedFlow`.                                                                                                                                                                                                                                                                                                                                                                     |
| `narrowing.rs`                             | `NarrowTarget`, `NarrowRoot`, `PropertyReceiver`, `Narrowing`, `Facts`, `ValueAliases`, `WhenCase`.                                                                                                                                                                                                                                                                                                                                                                |
| `sparse.rs`                                | `SparseKey`, `SparseMap`, `SparseSet`.                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `flow.rs`, `flow/plan.rs`, `flow/build.rs` | Structural control-flow points and edges (`FlowSkeleton`, `FlowPoint`, `FlowEdgeKind`), control-region instructions (`FlowControl`, `FlowArm`, `PatternTest`), continuation routes (`FlowTransfer`, internal route context, `finally_clauses`), the `JumpTargets` relation, `WhenCoverage`, and the cached `flow_plan` and `flow_skeleton` queries.                                                                                                                |
| `walk.rs`                                  | Non-recursive worklist traversal primitives (`HirNode`, `WalkStep`, `each_child`, `each_pat_expr`, `walk_body`), including pattern-embedded expressions (`Pat::Literal`) and qualified creation outer expressions.                                                                                                                                                                                                                                                 |
| `java_body_class_signature.rs`             | `java_body_class_signatures`, `BodyClassSignatureType`, `BodyClassSignaturePlace` for Java local and anonymous class signature type lookup.                                                                                                                                                                                                                                                                                                                        |
| `local_anon_lookup.rs`                     | Canonical `TypeId` minting (`anonymous_class_type_id`, `local_class_type_id`, `body_class_type_id`) and member/signature/type-parameter lookup for body-local and anonymous classes.                                                                                                                                                                                                                                                                               |
| `lower/`                                   | `entry.rs` (`lower_function_body`), `ctx.rs` (`LoweringCtx`), `inner.rs` (members of anonymous and local classes), `class_init.rs` (`class_init_parts`), `util.rs`, `util_tests.rs`, `lower_java/` (`mod`, `driver/`, `expr`, `field_init`, `introduction`, `kind`, `sites.rs`, `sites/{declarations,invocation}.rs`, `stmt/`, `switch`), and `lower_kotlin/` (`mod`, `driver/` including `expr_primary.rs`, `expr/`, `kind`, `members`, `sites`, `stmt`, `when`). |
| `counters.rs`                              | Lowering and scope telemetry counters (`SCOPE_PROBES`, `SCOPE_STEPS`, `BODIES_LOWERED`, `CLASS_INIT_BODIES_LOWERED`, `EXPRS_LOWERED`).                                                                                                                                                                                                                                                                                                                             |

Java local and anonymous class signatures read from the body CST use
`vlie-declaration-index`'s source nullability normalization after
extraction, so their declaration and type-use annotations resolve in the
owning file (SPC-0500).

### Salsa queries and `FunctionLoc` addressing

The principal body, anchor, contract, and flow queries in
`crates/frontend/vlie-hir-queries/src/lib.rs`,
`crates/frontend/vlie-hir-queries/src/bodies.rs`,
`crates/frontend/vlie-hir-queries/src/contracts.rs`, and
`crates/frontend/vlie-hir-queries/src/flow.rs` are:

```rust
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn function_body<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodyWithSourceMap<'db>>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_sites<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodySites<'db>>;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn decl_name_ranges(db: &dyn Db, file: SourceFile) -> Arc<[TextRange]>;

#[salsa::tracked(lru = 128, returns(clone))]
fn declaration_ptrs(db: &dyn Db, file: SourceFile) -> Arc<[CstPtr]>;

#[salsa::tracked(lru = 128, returns(clone))]
fn declaration_starts(db: &dyn Db, file: SourceFile) -> Arc<[u32]>;

#[salsa::tracked(lru = 128, returns(copy))]
fn body_base_offset_value(db: &dyn Db, func: FunctionLoc<'_>) -> Option<u32>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_syntax(db: &dyn Db, func: FunctionLoc<'_>) -> Option<rowan::GreenNode>;

#[salsa::tracked(lru = 128, returns(copy))]
fn file_has_contract_candidate(db: &dyn Db, file: SourceFile) -> bool;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn function_contract<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[ContractEffect]>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
fn flow_plan<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowPlan<'db>>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn flow_skeleton<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowSkeleton<'db>>;
```

`vlie_inference_bodies::inference` dispatches to bounded
`inference_acyclic` or uncapped `inference_cyclic` (backed by
`inference_cyclic_inner`) for the first stage, then uncapped
`inference_complete` (backed by `inference_complete_inner`) where Kotlin
capture stability requires it. When `SourceFile::collect_lowering_facts`
is enabled, `inference` and `vlie_inference_bodies::body_lowering_facts`
share bounded, non-cyclic `body_inference_with_facts` for acyclic bodies
and the cycle-safe memos for bodies that may cycle (`SPC-0110`,
`SPC-0120`, `SPC-0700`). Each returns `Arc<InferenceResult<'db>>` using
the types defined in `vlie-hir-queries::inference`. Kotlin omitted
function and property types use a separate uncapped `implicit_return`
fixpoint (`REQ-1065`, `SPC-0540`).

`FunctionLoc` (`#[salsa::interned]`) addresses every lowerable body, and
the address is injective: `function_body` lowers exactly one body per
address, so a `ScopeIdx` that `function_body(db, func)` mints always
indexes that body's scope tree (`REQ-9107`):

```rust
#[salsa::interned(debug)]
pub struct FunctionLoc {
 pub file: FileId,
 pub item_loc: Option<ItemLoc>,
 pub owner: BodyOwner,
 pub inner_path: Option<Box<[InnerStep]>>,
}
```

- **Item-tree members** (`BodyOwner::Member(index)`,
  `inner_path: None`): `item_loc` and `index` identify a method,
  constructor, initializer block, Java field initializer, or enum
  constant creation (`REQ-9313`, `vlie_hir_queries::is_enum_constant`);
  a top-level function, or the value of a top-level Kotlin property, is
  member 0 of itself. An address with any other member index yields no
  declaration or lowered body.
- **Script statements** (`BodyOwner::Script`, `FunctionLoc::script`):
  The file-scope body (`item_loc: None`) of a Kotlin script's executable
  top-level statements. Declarations retain their own item-tree bodies.
  The service uses this body for on-demand statement inference and
  cursor lookup; it is outside `file_functions`' diagnostic enumeration.
- **Implicit default constructors** (`BodyOwner::DefaultConstructor`):
  Addresses a Java class's implicit default constructor (`super`)
  without colliding with declared or plugin-synthesized members. A
  default-constructor address yields an empty body if it names a
  non-Java file, a non-class declaration, a missing class, an anonymous
  class, or a class with a written or synthesized constructor. The same
  local-class predicate governs body enumeration and lowering.
- **Kotlin class initialization** (`BodyOwner::ClassInit`,
  `FunctionLoc::class_init`): Addresses what creating an instance of a
  Kotlin class or object runs of its own: superclass constructor
  arguments, `by` delegates of supertypes, property initializers and
  delegates, and `init` blocks, lowered as one body with the primary
  constructor's parameters, and their default values, as parameters. A
  `by` delegate of a supertype is a `Let` of that type with no name, so
  the type is what the expression is inferred for and checked against.
  `FunctionLoc::member` is `None` for it, and its address never names a
  member's body.
- **Kotlin accessors** (`BodyOwner::Accessor { property, setter }`,
  `FunctionLoc::accessor`): Address the getter or setter with a body of
  the property at `property` of the class, or of a top-level property
  when `property` is 0. Property lookup requires a member or accessor
  owner, and function lookup requires a member owner.
- **Annotation element-value bodies** use `FunctionLoc::annotations` and
  `BodyOwner::Annotations(Annotated::{Member, RecordComponents, Package})`
  to resolve the values in the scope of the annotated declaration (JLS
  6.3), an annotation between a Java method's type parameters and its
  result included. `Annotated::Package` holds a Java package
  declaration's annotations and a Kotlin file's `@file:` annotations.
  Top-level types, Java module declarations, Kotlin top-level functions,
  properties and typealiases, and `Annotated::Package` use the file
  scope (`item_loc: None`, tested by `FunctionLoc::in_file_scope`). A
  member type's annotations use its enclosing class's scope. Annotations
  on members, method and constructor parameters, and record components
  use the declaring class's scope, as do annotation-interface element
  `default` values.
- **Inner bodies** (`inner_path: Some(...)`): Each
  `InnerStep { class: InnerClass, member: InnerMember }` descends into
  an anonymous class (`InnerClass::Anonymous(i)`) or local class
  (`InnerClass::Local(i)`) declared in the parent body, addressing its
  `Method(i)`, `Field(i)`, `Initializer(i)` or `DefaultConstructor`, and
  in Kotlin its `ClassInit`, `Accessor { property, setter }` or
  `Property(i)`, the value of one property, which inference types on its
  own when an omitted property type depends on it. A constant of a Java
  local enum is a `Field(i)`, numbered after the enum's fields, whose
  body is its creation. `Annotations` holds the element values on the
  parts of the class that are no body of their own: a Kotlin primary
  constructor's parameters and the properties, a Java record's
  components and an enum's constants. `FunctionLoc::child` extends a
  path and `FunctionLoc::parent` pops the last step.
- **Bodies without an address**: A body built outside `function_body`,
  such as the Java field-initializer body constant evaluation lowers,
  mints scopes of its own; `vlie-name-resolution` entry points therefore
  take the `&BodyWithSourceMap<'db>` whose arena minted the scope they
  resolve in rather than re-deriving it via `function_body(db, func)`.
- **File enumerators**:
- `file_functions(db, file)` enumerates, at every nesting depth,
  functions, methods, constructors and Java initializer blocks, then the
  bodies of the members of anonymous and local classes in breadth-first
  order (`REQ-9781`). A Java file adds default constructors. A Kotlin
  file adds each class initialization that runs anything, each accessor
  with a body, each enum entry's creation and each top-level property's
  value (`REQ-6891`); its `init` blocks are part of the class
  initialization and not listed apart.
- `class_init_property_values(db, class_init)` enumerates the
  independent value bodies that give implicitly typed member properties
  their types, including members of local and anonymous classes. The
  initializer, delegate or expression-bodied getter that supplies an
  omitted type records the property name range in
  `BodySourceMap::implicit_property_name_at`.
- `declared_bodies(db, file, root)`: Pairs each body the item tree
  declares, Java field initializers included, with the syntax node it is
  lowered from, without lowering any. A class initialization has one
  node per part. Together with `InnerBodies::sites_at`, which gives the
  same for the members of a class a body declares, it is how editor
  requests find the bodies at a position.
- `file_field_initializers(db, file)`: Enumerates Java field
  initializers and enum constant creations at all depths, including
  anonymous and local class fields (empty for Kotlin).
- `file_annotation_bodies(db, file)`: Enumerates the annotation
  element-value bodies of a Java or Kotlin file's package or file
  annotations, types, module declarations, members, and record
  components. `annotation_sites(db, file, root)` pairs each of them with
  the syntax node that carries the annotations. Excluded from
  `file_functions` and `vlie_inference_bodies::type_diagnostics` so
  inference does not duplicate or conflict with semantic annotation
  element-value checks.

No HIR structure retains a Rowan `SyntaxNode` (`REQ-2600`), and lowered
`Body` values are immutable across revisions (`REQ-2622`).

Per-body lowering resolves item-tree `FileAstId`s in `O(depth)` via the
memoized per-file `declaration_ptrs` query (`declaration_node_in_file`
in `bodies.rs`), avoiding repeated full-CST declaration walks across
members, accessors, default constructors, class initializers, annotation
bodies, and `function_declaration_node`. `JavaFieldInitLowering`
(`lower/java_field_init.rs`) owns one local `DeclarationNodeTable` for
the file-level flow pass and uses it for every class, written
constructor, and plugin cause; its local and anonymous class pass uses
the same table to find the file's top-level classes. The context stays
local to the consuming query.

### `Body`, arenas, and IDs

```rust
pub struct Body<'db> {
 pub exprs: Arena<Expr<'db>>,
 pub pats: Arena<Pat<'db>>,
 pub stmts: Arena<Stmt<'db>>,
 pub bindings: Arena<Binding<'db>>,
 pub labels: Arena<Label>,
 pub params: Box<[PatId<'db>]>,
 pub context_params: Box<[(PatId<'db>, TypeRef)]>,
 pub param_defaults: Box<[(PatId<'db>, ExprId<'db>)]>,
 pub annotation_values: Box<[ExprId<'db>]>,
 pub properties: Box<[BindingId<'db>]>,
 pub constructor_properties: Box<[BindingId<'db>]>,
 pub lateinit_locals: Box<[BindingId<'db>]>,
 pub initialized_class: Option<smol_str::SmolStr>,
 pub backing_field: Option<BindingId<'db>>,
 pub constructor_delegations: Box<[(ExprId<'db>, TypeRef)]>,
 pub body_expr: Option<ExprId<'db>>,
 pub anonymous_classes: Box<[AnonymousClassInfo]>,
 pub local_classes: Box<[LocalClassInfo]>,
 pub for_update_exprs: ExprSet<'db>,
 pub loop_condition_tests: ExprSet<'db>,
 pub statement_exprs: ExprSet<'db>,
 pub local_declarations: ArenaMap<BindingId<'db>, StmtId<'db>>,
}
```

Arena indices (`ExprId`, `PatId`, `StmtId`, `BindingId`, `LabelId`) are
32-bit `la_arena::Idx` handles. Arenas grow monotonically during
lowering. `validate_body` verifies that every referenced arena index
lies in bounds (`REQ-2601`), including expression fields, lambda
signature defaults and varargs, annotation argument lists on expressions
and bindings, `context_params`, `constructor_properties`, `ExprSet` side
tables, and `local_declarations`, and verifies that `Body::properties`
is sorted in `(name, binding)` order. The corpus and
`vlie check --strict` (`SPC-0750`) use this structural validator.
`body_expr: None` stays distinct from `Some(Expr::Missing)` so consumers
and corpus checks distinguish bodyless declarations from CST error
recovery.

The three `ExprSet` tables preserve syntactic distinctions across
lowering for `vlie-cfg-queries` (reachability `J20001` and `K20003`) and
`vlie-inference-bodies`. An `ExprSet` holds its expressions sorted and
deduplicated, and `ExprSet::contains` answers by binary search, so a
pass that asks about each loop or statement of a body costs its size up
to a logarithmic factor (`REQ-8530`):

- `for_update_exprs`: Marks `ForUpdate` statement-expressions in basic
  `for` loops (exempt from JLS 14.21 unreachable-statement errors).
- `loop_condition_tests`: Distinguishes synthetic `if (!cond) break`
  loop tests from source `if` statements (which allow JLS 14.21
  conditional compilation). Kotlin `while`, `do-while` and `for` use the
  same test. A Kotlin `for` tests `hasNext()` before `next()`, so
  exhaustion can exit before the first iteration. A label directly on a
  Kotlin loop supplies its `LabelId`, including for the loop inside the
  lowered `for` block.
- `statement_exprs`: Records every Java expression statement's
  expression (including unbraced `if`/`else`/loop bodies, basic `for`
  init and update items, and switch-statement rule expressions, but not
  switch-expression rules), so `vlie-inference-bodies` can tell a
  discarded value from one a context reads (such as `void` result typing
  for signature-polymorphic invocations, JLS 15.12.3).

`local_declarations` maps each local whose pattern is a plain binding to
the `Stmt::Let` that declares it, recorded as lowering allocates the
statement, so a reader of one local's declaration, such as the constant
evaluator (`SPC-0600`), finds it without scanning the body's statements
(`REQ-8530`).

`lateinit_locals` records Kotlin local declarations carrying the
`lateinit` modifier in source order, including an invalid
`lateinit val`. Flow diagnostics exclude reads of these bindings from
compile-time definite assignment, while declaration validation reports
invalid modifiers (SPC-1720). Member properties do not enter this list.

### Expressions, operators, and literals

Java numeric and boolean literal lowering uses Unicode-translated token
text, preserving the original source ranges. Java integer literals
retain their two's-complement bits at the declared width. The decimal
magnitude `9223372036854775808L` is legal only under unary minus (JLS
3.10.1). Lowering preserves its high bit so wrapping negation produces
`Long.MIN_VALUE` during constant evaluation. In Kotlin,
`parse_kotlin_int_literal` saturates any literal past `Long`'s range
(including `9223372036854775808`, which `kotlinc` rejects with `K00016`
even under unary minus) to `i64::MAX` so no downstream check reads an
overflowed literal as zero.

Defined in `crates/frontend/vlie-hir-model/src/expr.rs`:

| `Expr` variant                                                                                | Description                                                                                                                                                                                                                                                                                |
| --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Missing`                                                                                     | Recovery placeholder for an unlowerable CST / `ERROR` node.                                                                                                                                                                                                                                |
| `Literal(Literal)`                                                                            | `LiteralKind`: `Unit`, `Bool(bool)`, `Int(i64)`, `Long(i64)`, `Float(f32)`, `Double(f64)`, `Char(u16)` (UTF-16 code unit, preserving lone surrogates), `String(JvmString)` (decoded escapes, preserving lone surrogates), `UInt(u64)` and `ULong(u64)` (Kotlin unsigned literals), `Null`. |
| `LocalRef(BindingId)`                                                                         | Local variable resolved during lowering.                                                                                                                                                                                                                                                   |
| `Path(Path)`                                                                                  | Unresolved name segments (`Box<[SmolStr]>`) resolved by `vlie-name-resolution`/`vlie-inference-bodies`.                                                                                                                                                                                    |
| `This { qualifier }` / `Super { qualifier }`                                                  | Optional qualifier for `Outer.this` or `this@Label`.                                                                                                                                                                                                                                       |
| `ClassLiteral(TypeRef)`                                                                       | Java `T.class`.                                                                                                                                                                                                                                                                            |
| `ClassRef(ClassRefTarget)`                                                                    | Kotlin `T::class` or `x::class`. The target is a `Type(TypeRef)` for a type written as one (`Array<Int>::class`), or an `Expr(ExprId)`, which may be a bare or qualified name of a type that only inference tells from a value. `X::class.java` is a `FieldAccess` on it.                  |
| `Call { receiver, method_name, args, arg_names, type_args, outer }`                           | Unqualified or receiver call; `arg_names` holds Kotlin named-argument labels; `outer` holds the outer instance of Java `outer.super(...)`.                                                                                                                                                 |
| `FieldAccess { receiver, name }`                                                              | Field or property read.                                                                                                                                                                                                                                                                    |
| `Index { base, index }`                                                                       | Single-index access; Kotlin multi-index lowers to `Call("get", ...)`.                                                                                                                                                                                                                      |
| `MethodRef { receiver, type_ref, method_name, type_args }`                                    | Java method reference or Kotlin callable reference. A Java parameterized qualifier lowers from its type CST into `type_ref`. Explicit arguments after `::` lower into `type_args`.                                                                                                         |
| `BinaryOp { lhs, rhs, op }` / `UnaryOp { expr, op }`                                          | `UnaryOp`: `Plus` (Java unary `+` promotion, JLS 15.15.3, and Kotlin `unaryPlus`), `Neg`, `Not`, `BitNot`.                                                                                                                                                                                 |
| `Assign { target, value }` / `CompoundAssign { target, value, op }`                           | Simple and compound assignment.                                                                                                                                                                                                                                                            |
| `PreIncrement`, `PreDecrement`, `PostIncrement`, `PostDecrement`                              | Prefix and postfix increment/decrement.                                                                                                                                                                                                                                                    |
| `If { condition, then_branch, else_branch }`                                                  | `if` statement/expression and Java ternary `?:`.                                                                                                                                                                                                                                           |
| `Loop { body, step, label }`                                                                  | Canonical loop node for `for`, `while`, `do-while`, and enhanced `for`. `step` runs between one run of the body and the next, and is where `continue` goes: a basic `for`'s update list or a `do-while`'s exit test (`REQ-6893`).                                                          |
| `Assert { condition, message }`                                                               | Java `assert` (JLS 14.10), which evaluates nothing in a run without assertions (`REQ-6895`).                                                                                                                                                                                               |
| `ForEach { source, op }`                                                                      | An operation of Java's enhanced `for`, `ForEachOp::{Start, HasNext, Next}`, which the type of `source` makes an array access or a call of an `Iterable`'s or `Iterator`'s method (`REQ-6899`).                                                                                             |
| `Break { label, value }` / `Continue { label }`                                               | Loop/switch exit and continuation (`value` for Kotlin labeled breaks).                                                                                                                                                                                                                     |
| `Return { value, target }` / `Yield { value }` / `Throw(ExprId)`                              | Control-flow exits (`target` for Kotlin labeled returns).                                                                                                                                                                                                                                  |
| `Block { stmts, tail, label }`                                                                | Statement block with optional result `tail` and label.                                                                                                                                                                                                                                     |
| `Match { scrutinee, arms, is_expression }`                                                    | Java `switch` and Kotlin `when`. A `when` has `is_expression` where its value is used: outside statement position, as a `when` subject or entry condition/guard, or as the last statement of a lambda or of a branch whose own value is used.                                              |
| `WhenIn { subject, container, negated }`                                                      | Kotlin `when` `in`/`!in` entry condition testing `subject in container` (negated for `!in`). `subject` is evaluated once before the branches and is not a child of the condition.                                                                                                          |
| `Cast { expr, target_type, safe }`                                                            | Cast (`safe: true` for Kotlin `as?`).                                                                                                                                                                                                                                                      |
| `TypeCheck { expr, target_type, negated, binding, pattern }`                                  | Java `instanceof` (optional type-pattern `binding` or record `pattern`) and Kotlin `is`/`!is`.                                                                                                                                                                                             |
| `New { type_ref, args, type_args, outer, diamond }`                                           | Object creation, including qualified `outer.new Inner` and diamond `new Foo<>`.                                                                                                                                                                                                            |
| `NewAnonymous { base_type, args, anonymous_type_id, outer }`                                  | Java anonymous class or Kotlin object literal (`DeclOrigin::Anonymous`).                                                                                                                                                                                                                   |
| `ArrayNew { element_type, dimensions, initializer }` / `ArrayInit { element_type, elements }` | Array creation (`dimensions` holds sized bounds, whose annotations are in `BodySourceMap::dimension_annotations`; unsized `[]` layers are on `element_type`) and array/Kotlin collection literals.                                                                                         |
| `Lambda { params, param_types, return_type, signature, label, body }`                         | Lambda or anonymous function.                                                                                                                                                                                                                                                              |
| `SafeCall { receiver, call }`                                                                 | Kotlin `?.` (`call` is `FieldAccess` or `Call`, `REQ-2603`).                                                                                                                                                                                                                               |
| `Elvis { expr, fallback }` / `NotNullAssert(ExprId)`                                          | Kotlin `?:` and `!!`.                                                                                                                                                                                                                                                                      |
| `Try { body, catches, finally, resource }` / `Synchronized { lock, body }`                    | Exception handling and Java `synchronized`. `resource` names the resource that `finally` closes (`REQ-6897`).                                                                                                                                                                              |
| `StringConcat(Box<[ExprId]>)` / `Spread(ExprId)` / `Annotated { expr, annotations }`          | Kotlin string templates, spread `*expr`, and annotated expressions.                                                                                                                                                                                                                        |

Java lambda parameter types retain array dimensions after the parameter
name (JLS 10.2) as well as variable-arity dimensions (JLS 15.27.1).

The body of a record's compact constructor has the record's components
as its parameters (JLS 8.10.4.2). `BodySourceMap::is_record_component`
tells such a binding, whose name is in the header, from another
parameter. `navigation::class_property` in `vlie-analysis` gives editor
requests the component's field in place of the binding, so a component
is one symbol in every body.

`BinaryOp` variants are `Add`, `Sub`, `Mul`, `Div`, `Mod`, `And`, `Or`,
`BitAnd`, `BitOr`, `Xor`, `Shl`, `Shr`, `UShr`, `Eq`, `Ne`, `RefEq`,
`RefNe`, `Lt`, `Gt`, `Le`, `Ge`, `In`, and `NotIn`. `RefEq` and `RefNe`
are Kotlin's `===` and `!==`; Java's `==` is `Eq`. `And`/`Or` stay
distinct from `BitAnd`/`BitOr` in HIR (`&&`/`||` vs. Java `&`, `|`,
`&=`, `|=`, `REQ-2608`) rather than splitting during inference because
`vlie-cfg-queries` needs short-circuit control-flow edges while taking
no `InferenceResult` (`REQ-2700`).

### Statements, patterns, bindings, and `DefId`

- `Stmt<'db>` (`crates/frontend/vlie-hir-model/src/stmt.rs`):
- `Let { pat, type_ref, initializer, delegate, is_mutable }` —
  `delegate` holds Kotlin `by <expr>` property delegates (for both local
  `val x by d` properties and class-member `by` properties lowered in
  the class's initialization body (`function_body` at
  `FunctionLoc::class_init`) and typed like a local delegate) separately
  from `initializer` (`REQ-7905`). Keeping `delegate` distinct from
  `initializer` prevents a delegate expression's own type (such as
  `Lazy<Int>`) from mis-typing the binding or corrupting
  declared-vs-initializer checks. Both `initializer` and `delegate`
  lower against the pre-declaration scope before the binding's own scope
  is pushed. Kotlin local declaration scopes carry their lexical block
  continuation flag, which the scope index uses to group local
  overloads. `BodySites` records the written lexical block ranges of
  Kotlin local declarations and local classes for call lookup. Every
  `Stmt::Let` consumer (`each_child`, `validate_body`,
  `vlie-cfg-queries`, `vlie-inference-bodies`,
  `vlie-gold::hir::StmtDebug`) traverses `delegate`, and
  `vlie-cfg-queries` treats `delegate` as evaluating and definitely
  assigning the binding.
- `Expr(ExprId<'db>)`.
- `Pat<'db>` (`crates/frontend/vlie-hir-model/src/pat.rs`): `Missing`,
  `Wild`, `Bind { binding, subpat }`, `Literal(ExprId)`,
  `TypeTest { type_ref, binding, negated }` (`negated` for Kotlin
  `!is T`), `Destructure { type_ref, fields }`, `Or(Box<[PatId]>)`.
- Auxiliary records (`crates/frontend/vlie-hir-model/src/binding.rs`):
- `Binding { name, is_mutable, annotations }`
- `Label { name }`
- `MatchArm { pat, guard, body, falls_through }` — for Java colon-form
  switch groups, `body` holds only that group's own statements and
  `falls_through` is `true` for every group except the last.
- `CatchClause { binding, exception_types, body }`
- `AnnotationRef { name, qualifier, arguments }`
- `DefId<'db>` (`crates/frontend/vlie-hir-model/src/def_id.rs`): Plain
  struct deriving `Clone, PartialEq, Eq, Hash` (not
  `#[salsa::interned]`, because `DefKind<'db>` already wraps
  Salsa-interned handles `TypeId<'db>` and `FunctionLoc<'db>` or small
  keys `u32`/`u16`/`BindingId`, avoiding a second Salsa interning table
  and indirection overhead). `DefKind<'db>` variants are `Type(TypeId)`,
  `TypeAlias(TypeAliasLoc)`, `Function(MemberId)`, `Field(MemberId)`,
  `Property(MemberId)`, `Constructor(MemberId)`,
  `Local { body_owner, binding }`, `TypeParam { owner, index }`, and
  `Package(vlie_salsa::Name)`, where `MemberId<'db>` pairs
  `owner: TypeId<'db>` with `index: u32`. The interned package name
  keeps `size_of::<DefId<'db>>` at most 16 bytes. Equality and hashing
  compare `DefKind` structurally. `DefKind::Local` is valid only within
  the inference revision (and Salsa-tracked queries directly invalidated
  by that body's `function_body`/`inference`) that produced it
  (`REQ-2621`), and persistent or cross-request structures (`SymbolId`,
  `FileUsages`) exclude `DefKind::Local`.

### Source map (`BodySourceMap`)

`CstPtr` (`crates/frontend/vlie-hir-model/src/source_map.rs`) holds an
owned range and syntax kind. Its `kind`, `range_in_body`, `file_range`,
and `node_in_file` accessors read the position and kind. `node_in_file`
resolves the pointer in the current file's CST in `O(depth)` by
descending via `child_or_token_at_range`. If an empty range meets
multiple recovery nodes at one offset, it searches the containing paths
for the recorded kind. It returns `None` when the rebased range
overflows or lies outside the supplied tree. `file_range` and
`node_in_file` receive the declaring body's base offset; `from_node`
takes the same base when constructing a search pointer. The stored
ranges are relative to the full declaring syntax. Lowering records its
source sites before normalizing them against the anchor; file-facing
readers add the current base and lookups subtract it. The body and site
results can backdate when earlier text shifts their declaration without
changing its syntax. Inference diagnostics use the same body-relative
coordinates, including reported, suppression, and check positions and
replacement ranges. `type_diagnostics` materializes them at the file
boundary through `InferenceResult::diagnostics_at`. Related locations
retain their own file coordinates.

`body_base_offset(db, func)` projects the declaration's start from the
current CST. A file-level declaration is indexed by its `FileAstId`
through the file's `declaration_starts` query. The per-body offset
projection is tracked independently, so a change to another declaration
can backdate it. The class declaration anchors class initialization and
Kotlin member property values, which can read constructor parameters. A
record anchors its constructors, because the parameters of a compact one
are the components in the record's header (JLS 8.10.4.2). An accessor
uses its property's start, since a getter can supply the type at the
property name. Nested bodies read their declaration pointers from their
declaring body. A script or missing declaration uses zero as the public
base offset. Body syntax uses the optional declaration anchor, so a
missing declaration cannot resolve to an unrelated one at zero.

The forward and back maps are writable within `vlie-hir-queries`.
Consumers read expressions and patterns through `expr_for_node` and
`pat_for_node`, or inspect the maps and source-pointer iterators.
`expr_node` and `binding_node` take the body base and file root. Other
source pointers resolve through `CstPtr::node_in_file`. A source range's
final byte is used for a block-end diagnostic when no closing token is
available; an empty range remains empty. Source entries distinguish a
recorded synthetic node from an absent entry. Site metadata is exposed
through individual lookups and iterators rather than the underlying
tables. Positional site accessors with the `_in_body` suffix return
coordinates relative to the owning declaration, for use by inference and
other body-local consumers. Source-map range accessors use the same
`_in_body` suffix for local ordering and `_at` for file-coordinate
projection. Node lookups reject syntax preceding the anchor, and
distinguish pointer kind as well as range. File-coordinate source-map
range and position accessors reject offsets that cannot be represented
by `TextSize`. An optional site is absent, a required range is empty,
and a local function retains its identity with no return-type anchor. An
inner body whose member address is invalid has no declaration anchor.
Diagnostic context offsets and replacements that cannot be represented
are absent, while related locations retain their own anchors. Inner body
site enumeration omits unrepresentable ranges. The Java and Kotlin site
recorders skip unrepresentable source coordinates before consulting the
CST.

`BodySourceMap<'db>` stores:

- Bidirectional forward/back maps for expressions, patterns, statements,
  and bindings (`expr_map`/`expr_map_back`, `pat_map`/`pat_map_back`,
  `stmt_map`/`stmt_map_back`, `binding_map`/`binding_map_back`).
  Synthetic nodes map to `None`; every source-backed node maps to its
  `CstPtr` (`REQ-2602`, `REQ-8139`). For an annotated Java name such as
  `@A C.f`, the receiver `C` maps to its `NAME_REF` and the complete
  field access maps to the enclosing `NAME_EXPR`. Each intermediate
  selection in a longer chain owns its corresponding `NAME_REF`.
- `binding_names`: Identifier `TextRange` of each source-declared
  binding (`binding_name_range`).
- `unresolved_jump_labels`: Kotlin labeled jumps (`return@forEach`,
  etc.) targeting an enclosing inline call site for inference to
  resolve.
- `BodyWithSourceMap::returned_scope` (`call_labels.rs`): which function
  or lambda around it a `return` leaves, for the control-flow graph and
  type inference alike. It walks the function literals from the
  innermost out. A lambda with a written `label@` answers to that label
  only, and one without a label to the name of the function it is an
  argument of (`Body::call_argument_labels`), so in
  `run@{ run { return@run } }` the inner lambda's implicit label hides
  the outer written one, while `run@{ inner@{ return@run } }` leaves the
  outer lambda. A `fun` expression or a local function answers to an
  unlabeled `return` and to its own label, and no `return` crosses it. A
  `return` that leaves none of them returns from the function the body
  is of.
- `trailing_lambda_calls`: Kotlin `Expr::Call` nodes whose final
  argument was written as a trailing lambda outside parentheses.
- `local_funs`: Kotlin `Expr::Lambda` nodes lowered from local or
  anonymous `fun` declarations (`BodySourceMap::is_local_fun`), whose
  explicit returns produce values unlike the last statement of a lambda
  literal.
- `unlowered_capture_names`: Local names that may be captured by code
  outside the body's graphs (anonymous and local class members, object
  literals, and Kotlin local function parameter defaults), queried
  through `BodySourceMap::may_capture_name`.
- `implicit_return_anchor`: the end of the parameter list of the Kotlin
  function a body is, when that function has an expression body and no
  return type, which is where the return type would be written. It is
  `None` for any other body, and for a function whose recovered syntax
  has no parameter list.
- `implicit_return_funs`: each Kotlin `Expr::Lambda` of a local `fun` or
  a `fun` expression with an expression body and no return type, mapped
  to the end of its parameter list, or to `None` when recovered syntax
  has none. The entry stays without the offset, so inference still reads
  the body as the function's type.
- `block_braces`: the offset of the `{` of each `Expr::Block` written
  with braces (a lambda literal's body records none).
- `convention_sites`: each `ConventionSite` pairs an expression with the
  source that calls its convention function and a `ConventionSiteKind`
  (`Delegate`, `ValueCall` or `Unnamed`). Every call that writes a
  callee name has a `ValueCall` site at it, and inference decides
  whether the name is a value's.
- Diagnostic positioning and semantic metadata maps: `report_sites`
  (where a synthetic node such as enhanced-`for` `next`, implicit
  `super`, TWR `close`, or the call or access inside a `SafeCall`
  reports diagnostics), `catch_keywords`, `statement_keywords`,
  `binding_pattern_heads` (JLS 14.11.1 fall-through into pattern
  bindings), `member_names`, `conflicting_pattern_variables` (JLS
  6.3.1), `invocation_sites`, `selection_sites`,
  `method_selection_sites`, `resource_closes`
  (`ResourceClose::{Declared, Expression}`), and `parenthesized`.
  `member_names` includes a Kotlin callable reference's selected
  identifier, including when its qualifier is absent; access and
  missing-name diagnostics point at that identifier.
- Java lowering unwraps `PAREN_EXPR` to its inner `ExprId` and records
  the outermost parenthesized `TextRange` in
  `BodySourceMap::parenthesized` rather than adding an `Expr::Paren` HIR
  node, so flow, constant evaluation, inference, and shared Kotlin/Java
  walkers never need to unwrap parentheses for the single
  `Attr.visitParens` rule (`J01107`).
- `diagnostics`: Reserved exclusively for internal lowering diagnostics
  drained by `vlie_analysis::hir::hir_diagnostics`; because lowering
  runs iteratively on explicit heap stacks without a per-body recursion
  cap, normal and deeply nested bodies leave it empty (`REQ-9889`).

### Non-recursive HIR traversal (`walk.rs`)

`crates/frontend/vlie-hir-model/src/walk.rs` provides
`HirNode::{Expr, Stmt}`, `each_child`, `each_pat_expr`, and `walk_body`
so analyses traverse arbitrarily deep HIR trees (including
pattern-embedded expressions) using an explicit worklist without risking
stack overflow. Child lookup, pattern expression projection and the walk
ignore dangling arena IDs. The walk guards the active ancestor path
against cycles and preserves separate source-order visits to a shared
child. `each_child` yields each expression from one parent: the receiver
of a `SafeCall` is a child within its selector only, as the selector's
own receiver or, for `x?.(f)()`, under the `NotNullAssert` that is its
first argument, so a walk visits each link of a chain once. A synthetic
safe call without a valid selector shape visits its remaining receiver
directly.

### Lowering driver and language lowering

`lower::lower_function_body(db, func)`
(`crates/frontend/vlie-hir-queries/src/lower/entry.rs`) dispatches:

1. `func.inner_step(db)` -> `lower_inner_member` (anonymous/local class
   methods, fields, initializers, local default constructors).
2. `func.annotated(db)` -> `lower_annotation_body` (annotation
   element-value bodies).
3. `BodyOwner::Script` -> executable Kotlin script statements in a
   synthetic HIR block, retaining each statement's CST source pointer.
4. `BodyOwner::DefaultConstructor` ->
   `lower_java::lower_default_constructor`.
5. `BodyOwner::ClassInit` -> the Kotlin class initialization lowering,
   over `class_init_parts` with the primary constructor's parameters.
   `BodyOwner::Accessor` -> the accessor's own lowering.
6. Otherwise resolves the `ItemTree` member/top-level function via
   `declaration_node_in_file`, creates `LoweringCtx`, and dispatches to
   `lower_java` (methods, constructors, initializers, field
   initializers, enum constants) or `lower_kotlin` (both
   `Language::Kotlin` and `Language::KotlinScript`). If the CST node is
   missing, returns `empty_body_with_source_map` (`body_expr: None`).

The accessor, default-constructor, class-init, annotation declaration,
and `function_declaration_node` paths all resolve IDs through the cached
`declaration_ptrs` table (`declaration_node_in_file`).

Lowering records lexical scopes in `BodyScopes`
(`crates/frontend/vlie-hir-model/src/scopes.rs`, re-exported by
`vlie-name-resolution::scopes`) for functions, blocks, Java
post-declaration regions (`ScopeKind::Declaration`), `for` loops,
lambdas, `when` subjects, `catch` clauses, try-with-resources headers,
and Java pattern scopes (`REQ-8366`). Because `vlie-hir-queries` has no
access to name resolution or resolved types, `ScopeData` stores
unresolved `PatternIntroduction` rules evaluated downstream by
`vlie-name-resolution`.

`BodyScopes` is read-only once built and carries an index of its tree
(`crates/frontend/vlie-hir-model/src/scope_index.rs`) that lowering
builds with it, once every binding is lowered. One iterative depth-first
walk from the parentless scopes numbers each scope as an interval
holding exactly the intervals of the scopes it encloses, so a scope
reparented during lowering is numbered under its new parent. Per binding
name the index keeps the scopes declaring it in walk order (with the
binding of the name a scope declares last), and separately the lambda
scopes and the scopes that open a block of their own (every kind but
`Pattern` and `Declaration`), each entry linked to the nearest entry
around it. A list of more than one entry also records the walk positions
where its innermost open entry changes, with the entry active from
there. `BodyScopes::bindings_named(scope, name)`,
`BodyScopes::lambda_scopes(scope)` and `BodyScopes::block_scope(scope)`
find the entry active at `scope`'s position by one binary search over
those changes (a single entry is checked against its interval), then
follow the links outward, nearest first, whatever the depth of the tree
and however many closed sibling entries precede `scope`; each search
adds the positions it inspects, and each entry it steps to, to the
`scope_probes` counter. Inference reads the receivers of the function
literals around a name from its lambda scopes, and Java's pattern
variable redeclaration check reads the scopes declaring a binding's name
and the nearest block around it. `BodyScopes::local_named(expr, name)`
is the first binding `variables_named` finds at the scope of `expr`, the
local a simple name there refers to, which flow and inference
refinements resolve names through. `variables_named` skips Kotlin local
function bindings. `BodyScopes::is_try_resource` is a lookup in the set
of `try` resource bindings built with the scopes. `BodyScopes::encloses`
and `BodyScopes::strictly_encloses` compare two intervals. Outside
`vlie-hir-queries` a scope's parent is read with `ScopeData::parent`,
which `BodyScopes::enclosing` steps through too and which counts each
step as `scope_steps`: a walk outward that the index doesn't answer
costs the depth of the tree, and the body-scaling test (`SPC-0830`)
shows one in a per-body pass. Scope indices are relative to their own
arena: the same raw index can name a scope of another body, so a caller
passes only scopes of the body whose index it reads, and an index beyond
the arena finds nothing. `BodyScopes::without_bindings_of` builds the
tree with the bindings of some scopes removed, and its index with it.

#### Java lowering highlights

When a switch case lacks its colon, the parser can still attach
statements to the case. The first statement starts the body and ends the
label list. Lowering keeps an empty statement in that body and never
treats it as a constant expression. It keeps one in a block too, as an
empty block statement, so flow analysis can report it unreachable.

- **Release-sensitive `yield` lowering**: Java lowering reads the file's
  resolved target version. Below Java 14, a `YIELD_STMT` whose value is
  a `PAREN_EXPR` outside a switch expression lowers to an unqualified
  `Expr::Call` of `yield`, with the inner expression as its single
  argument (REQ-5265, JLS 3.9 and 14.21). The call is a statement
  expression and maps its method name and argument-list opening
  parenthesis to their source ranges. The Java body sites record the
  opening parenthesis as the invocation position and the argument's own
  range and position, including only parentheses within that argument.
  Lambda arguments participate in invocation inference. Genuine yield
  statements lower to `Expr::Yield` and do not mark their lambda values
  as invocation arguments. The CST remains release-independent.

- **Declarations and type-use annotations**: `LOCAL_VAR_DECL` lowers to
  one `Stmt::Let` per declarator, skipping `MODIFIER_LIST`, type nodes,
  and type-use annotations when locating initializers (`REQ-2619`).
  Type-use annotations on `new @A T @B [n]`, `@A T::m`, and
  `(@A T) expr` are ignored as metadata (`REQ-2620`) so metadata never
  becomes a synthetic initializer or operand that misleads definite
  assignment or type checking; every Java grammar position accepting
  type-use annotations applies this guard. Local
  `CLASS_DECL`/`INTERFACE_DECL`/`ENUM_DECL`/`RECORD_DECL` declarations
  register in `Body.local_classes` without emitting a statement
  (`REQ-8138`).
- **Implicit `super` and default constructors**:
  `lower_java::insert_implicit_super_call` prepends a synthetic `super`
  call with `report_sites` at the body's `{` whenever a Java constructor
  body contains no explicit `this(...)` or `super(...)` invocation.
  `lower_java::lower_default_constructor` synthesizes a body containing
  a single `super` call with `report_sites` at the `class` keyword for
  any Java `class` (excluding enums, records, and interfaces) without a
  declared or plugin-synthesized constructor, addressed via
  `BodyOwner::DefaultConstructor` or `InnerMember::DefaultConstructor`
  so `ItemTree` remains source-faithful while reusing inference's
  overload, access, deprecation, and checked-exception passes. A Java
  local class (excluding local interfaces, enums, and records) declaring
  no constructor gets an `InnerMember::DefaultConstructor` body whose
  `super` reports at the `class` keyword; an anonymous class gets no
  default constructor body because its constructor is selected at the
  `new` creation site (reported at `new` and at the class body's `{`).
- **Annotation element values**: `lower/annotations.rs` selects a
  declaration's annotations in both languages, a Kotlin declaration's
  use-site targets included. The annotation lowering implementation
  gives element values (including array elements, recursive
  nested-annotation values, and annotation-interface `default` values)
  as `Stmt::Expr` inside a synthetic `Expr::Block`, omitting annotation
  names and `key = value` element keys (which stay on
  `vlie_ide_symbol_queries::navigation::in_annotation` header-path
  resolution). Multi-declarator fields attach annotations only to the
  first declarator's body. The annotations on what a body itself
  declares (locals, lambda parameters, local classes, the members of an
  inner class and a try resource) lower into that body's
  `annotation_values`. No statement refers to those expressions, so the
  control-flow graph never contains them; inference types them after the
  body and reports nothing on them, because the semantic element-value
  checks do.
- **Java pattern-variable scopes (JLS 6.3.1–6.3.3)**:
  `lower_java/introduction.rs` computes bindings introduced when-true
  and when-false across `instanceof` patterns, `!`, `&&`, and `||`,
  pushing `ScopeKind::Pattern` scopes for conditional operands,
  branches, loops, switch guards, and switch bodies, and recording JLS
  6.3.1 conflicts in the source map, read through
  `BodySourceMap::conflicting_pattern_variables_at`. Each operator
  records each conflicting name once across its paired introduction
  sets. Statement-level introductions (after `if`, `while`, `do`, `for`,
  and labeled statements) are recorded as `PatternIntroduction` on
  `ScopeData::introduced_by` and evaluated on demand by
  `vlie-name-resolution::completion::introduction_in_force`.
- **Java switch lowering (`lower_java/switch.rs`)**: Both statement and
  expression switches lower to `Expr::Match` without diagnostics
  (`REQ-2612`). `lower_switch_body` pushes a `ScopeKind::Block` scope
  around the entire switch body because colon-form `SWITCH_CASE` nodes
  have no `BLOCK` CST node of their own (preventing case-local
  declarations from leaking into the enclosing block and shadowing
  declarations after the switch). Arrow-form rules (`case P -> body`)
  lower directly with `falls_through: false` (`REQ-2623`). Colon-form
  groups merge label-only prefixes (`case 1: case 2:`) into `Pat::Or`
  and lower each group's statements **once** into its own `MatchArm`
  with fallthrough only into the next colon-form group (`REQ-2625`).
  Recovery for mixed switch styles preserves the order of colon groups
  and arrow rules, and a label-only prefix preceding a rule receives its
  own empty group. Neither falls through across an arrow rule. Lowering
  never duplicates the statements of later groups into earlier arms.
  Such duplication breaks `vlie-cfg-queries`'s one-to-one
  `expr_block_map` invariant, disagrees with constant-aware JLS 14.22
  completion, and would create duplicate `BindingId`s for switch-block
  locals. An empty statement `;` inside a colon-form switch group is
  lowered as a `Stmt` (rather than dropped as in ordinary blocks) so the
  group counts as non-empty for `J19007` and `case 1: break; ;` reports
  `J20001` at `;`, matching javac's `JCCase.stats`. Local variables
  declared in a group open a `ScopeKind::Declaration` scope carried
  forward to subsequent groups in the switch block (JLS 6.3), while
  pattern variables stay confined to their own group. A malformed empty
  `case :` lowers its pattern to `Pat::Missing`.
- **Kotlin `when` lowering** represents an `else` entry with
  `Pat::Wild`, a single condition with its own pattern, comma-separated
  conditions with `Pat::Or` in source order, and a malformed empty entry
  without `else` with `Pat::Missing`. `is T` and `!is T` are a
  `Pat::TypeTest`, `negated` for the latter. An expression condition is
  a `Pat::Literal`, including in a subjectless `when`. An `in` or `!in`
  condition is a `Pat::Literal` of `Expr::WhenIn`, which holds the
  subject, the operand and the negation. A Kotlin `when` used as a
  `when` subject or as an entry condition or guard lowers with
  `is_expression: true`. Value position also propagates through the tail
  of a lambda's value-producing try and catch blocks. A standalone
  earlier `when` or one directly in a finally block uses statement
  position.
- **Java loops and `assert`**: A basic `for` lowers to
  `{ init; loop { if (!cond) break; body } step { update } }` and
  `do body while (cond)` to `loop { body } step { if (!cond) break }`,
  so a `continue` runs the update list and the condition test
  (`REQ-6893`). An enhanced `for` lowers to
  `{ let $iter = ForEach(source, Start); loop { if (!ForEach($iter, HasNext)) break; let x = ForEach($iter, Next); body } }`:
  lowering has no types, so the three operations say neither that the
  source is an array nor that it is an `Iterable`, and inference gives
  `$iter` the array's own type or the iterator's (`REQ-6899`). An
  `assert` stays an `Expr::Assert` instead of an `if` that throws,
  because a run without assertions evaluates neither of its expressions
  (`REQ-6895`).
- **Java try-with-resources (`lower_java/stmt/exception.rs`)**: Lowers
  `try (R r = init; ...) { body } catch ... finally ...` per JLS 14.20.3
  to one nested `Try` per resource,
  `{ R r = init; try { rest } finally { if (r != null) r.close(); } }`,
  where `rest` is the next resource's block and at last `body`.
  Resources close in reverse order (`REQ-2617`), each of them whatever
  the close of a later one throws, and a resource whose initializer
  throws isn't closed. `Try::resource` names the resource: when both the
  body and the close throw, the body's exception goes on with the
  close's added to its suppressed exceptions
  (`Throwable.addSuppressed`), where an ordinary `finally` replaces it
  (`REQ-6897`). An outer `Try` carries the user's `catch` and `finally`
  clauses when present (`REQ-2618`). Nesting `Expr::Try` rather than a
  resource-list variant lets definite assignment, reachability, flow,
  checked-exception analysis, and inference handle the statement as
  ordinary `Try` and `Call` nodes. `ScopeKind::TryResource` is popped
  before lowering user `catch` and `finally` clauses so resource
  variables stay in scope only in the resource list, try body, and
  implicit closes (JLS 6.3). Expression resources (`try (ac)`) bind to a
  synthetic `<resource>` variable; each implicit `close` is recorded in
  `BodySourceMap::resource_closes`
  (`ResourceClose::{Declared, Expression}`) and `report_sites`
  (`J23005`). Consumers identify implicit `close` calls exclusively via
  `BodySourceMap::resource_closes` and never by checking for a missing
  source pointer in `expr_map_back`.
- **Java enum constants (`REQ-9313`)**: Each Java enum constant is a
  body of its own addressed by `(enum ItemLoc, constant member_index)`,
  listed in `file_field_initializers` (per JLS 8.9.3, implicit
  `public static final` field) and walked by `inner_bodies_from`
  (`bodies.rs`) so methods, fields, and initializer blocks inside a
  constant's class body are inferred and checked; keeping one body per
  constant preserves incremental edit isolation and stable
  `DeclOrigin::Anonymous` identities. `lower_enum_constant` lowers
  `FIRST(1)` to `Expr::New` and `SECOND { ... }` to
  `Expr::NewAnonymous`, with `BodySourceMap::invocation_sites` mapping
  the creation to the `(` of `ARG_LIST` (or `NAME` when absent),
  matching `JavacParser.enumeratorDeclaration`. Inference resolves the
  creation directly to the enclosing enum (regardless of shadowing),
  evaluates arguments in a static context, exempts `is_enum_constant`
  bodies from `J14008`, and treats `DeclOrigin::Anonymous` declared at
  an `ENUM_CONSTANT` as extending the enum.

#### Kotlin lowering highlights

Lambda destructuring reads the `KT_DESTRUCTURING_COMPONENT` nodes in
source order. The synthetic lambda parameter supplies the receiver for
each component access through `Expr::LocalRef`. It retains the
parameter's source pointer without publishing a lexical binding, so a
written identifier cannot resolve to the synthetic parameter. A type
written after the destructuring list belongs to that parameter.
Individual component type annotations apply to their own bindings. The
entry's name supplies the binding and its source range, and an optional
type or `var` applies to that binding. An explicit selected property
supplies the field name. A positional access uses the entry's original
index, including skipped underscore entries. For lambda parameters,
local declarations, and loop variables, an untyped underscore suppresses
its component access. A typed underscore retains a synthetic component
access and an annotated `Stmt::Let` with `Pat::Wild`, so inference
receives the component's written type constraint without introducing a
binding (SPC-0580).

- **Bodies and ordering**: `lower_kotlin::lower_function_body` checks
  `EXPRESSION_BODY_STUB`, direct `= expr`, `KT_BLOCK`, or an `ERROR`
  child in body position (after the parameter list and any return type,
  and never on header-only `abstract`, `expect`, `external`, or
  interface declarations without `=` or `{`), lowering such a body-error
  to `Some(Expr::Missing)` mapped to that error node. Top-level
  functions after classes with `val`/`var` primary-constructor
  parameters lower normally (`REQ-8519`).
- **Callable references**: An explicit nullable qualifier such as
  `Obj?::ext` lowers into `MethodRef.type_ref` with its nullability,
  rather than an expression receiver. A generic type operand also lowers
  into `type_ref`. A Java method reference or Kotlin callable reference
  whose selected name is missing lowers with
  `method_name: MISSING_NAME`.
- **Calls and operators (`REQ-9307`)**: Call shaping follows the
  callee's syntax alone: `g(...)` lowers to
  `Call { receiver: None, method_name: "g" }` (with resolution and
  inference falling back to value lookup plus `invoke` when `g` is a
  function-typed local or property), `a.b(...)` to
  `Call { receiver: Some(a), method_name: "b" }`, `a?.b(...)`
  (`KT_SAFE_ACCESS_EXPR`) to `SafeCall { receiver, call: Call }` with
  the inner call reporting at the whole safe call through
  `report_sites`, as the `FieldAccess` of `a?.b` does, nested
  `f<T> { ... }` folds the bare type-argument call shell into its
  invocation. Only a wrapper with no actual call arguments or trailing
  lambda can serve as that shell. An invocation of a trailing-lambda
  call's result (`make { ... }()`) retains both invocations and their
  separate arguments and source sites. Trailing lambdas append to `args`
  (`f(a) { ... }`, which parses as an outer `KT_CALL_EXPR` holding the
  lambda around an inner one holding the parenthesized arguments, lowers
  as one `Call` whose head `call_head` finds in the inner node, so its
  `args` are the parenthesized arguments followed by the lambda,
  `REQ-2265`), named arguments populate `arg_names`, infix calls lower
  to receiver `Call`, `a..b` lowers to `Call("rangeTo")` and `a..<b` to
  `Call("rangeUntil")`, `type_args` holds the call's own
  `KT_TYPE_ARG_LIST`, multi-index access lowers to `Call("get")`, and
  arbitrary callable expressions lower to an explicit `invoke` call; a
  parenthesized selector `a.(f)(x)` lowers to `f.invoke(a, x)`, with `a`
  the receiver argument. A trailing lambda keeps its annotations and
  label (`f @Ann here@{ ... }`). A `return@f` to the function around it
  lowers to a plain `Return`. Binary arithmetic (`+`, `-`, etc.) lowers
  to `BinaryOp` and unary `+` to `UnaryOp::Plus`, and each is desugared
  to operator conventions during inference.
- **Destructuring, local functions, delegates, `when`**: Destructuring
  declarations (`val (a, b) = x`, `for ((a, b) in xs)`, lambda
  destructuring parameters) evaluate the value once into a synthetic
  `$destructured` binding, as `$iter` is one, and each component is a
  `Stmt::Let` of a `componentN` call (or field access for name-based
  destructuring) on its own `Expr::LocalRef` to it, reported at the
  value through `report_sites`; `_` emits nothing. Lowering records in
  `BodySourceMap::convention_sites` where source calls a convention
  function without naming it: a `by`, a `for` loop's iterable, a
  destructuring entry and the callee of a call of a value (`SPC-0290`).
  Local `fun` lowers to `Stmt::Let` of `Expr::Lambda` (`REQ-8138`),
  whose name is in scope in its own body. Lowering records local
  function bindings in `BodyScopes` so value lookup skips them while
  call lookup retains them. A local or anonymous function keeps its
  written return type in `return_type` and its receiver type, its type
  parameters with their `where` bounds, context parameters with their
  written types, its parameters' default values and its `vararg`
  parameter in `Lambda::signature` (`REQ-6885`).
  `BodySourceMap::implicit_return_funs` holds each local `fun` and `fun`
  expression with an expression body and no declared return type, with
  the end of its parameter list, or `None` when it has no parameter
  list. A member or top-level function of that shape, or a method of a
  local or anonymous class, records the same position in the
  `BodySourceMap::implicit_return_anchor_at` of its own body. Local
  `val x by d` and class-member `by` properties set
  `Stmt::Let::delegate` (`REQ-7905`). Property delegate lambdas resolve
  names in the lowering body's scopes (`REQ-8527`). Subject-less `when`
  uses `Literal(Bool(true))` as its scrutinee; `when (val x = e)` wraps
  a `Stmt::Let` and a `LocalRef` to it in a synthetic block, and its
  scope closes with the `when`; `KT_WHEN_GUARD` lowers to
  `MatchArm::guard`.
- **Loops (`lower_kotlin/stmt.rs`)**: Every loop lowers to `Expr::Loop`
  and leaves it through one exit test `if (!cond) break`, recorded in
  `loop_condition_tests`. `while (c) body` lowers to
  `loop { if (!c) break; body }` and `do body while (c)`
  (`KT_DO_WHILE_STMT`, lowered in expression position as well as
  statement position) lowers to `loop { body } step { if (!c) break }`,
  with `c` lowered inside the scopes of the body's block so that it
  reads the locals the body declares. `for (x in c) body` lowers to
  `{ val $iter = c.iterator(); loop { if (!$iter.hasNext()) break; val x = $iter.next(); body } }`,
  calling the operator functions Kotlin's `for` is defined by: `$iter`
  is a synthetic binding that no scope publishes, so no name lookup
  finds it and a source local spelled `` `$iter` `` keeps naming itself;
  each step call reads it through `Expr::LocalRef` and reports at `c`
  through `report_sites`, so `c` is evaluated once, before the loop, and
  the code after a `for` loop is reachable through the exit test. The
  loop variable is in scope in the body and keeps its written type as
  the `Stmt::Let`'s `type_ref`. A destructuring `for` binds the one
  `$iter.next()` call and takes the components from that. `label@`
  written directly on a loop is that loop's `Expr::Loop::label`, the
  target `break@label` and `continue@label` jump to, and one written on
  a lambda or an anonymous function, annotated or not, is its
  `Expr::Lambda::label`, the target of `return@label`.
- **Kotlin class initialization (`class_init.rs`,
  `lower_kotlin/members.rs`)**: `class_init_parts` lists the parts of a
  class or object that creating an instance runs, in the order they run:
  each primary constructor parameter with a default value, each
  supertype with constructor arguments or a delegate, then each property
  that gets its value there and each `init` block in source order. A
  property gets its value there when it has an initializer or a
  delegate, or a backing field that only an `init` block can fill, and
  not when it is abstract, `lateinit` or computed by its accessors. The
  parts lower into the one body of `BodyOwner::ClassInit`, each `init`
  block as a block of its own whose `{` `BodySourceMap::block_braces`
  records (`REQ-6891`). A property's binding is in no scope, since name
  lookup finds the member; `Body::properties` gives it to the analysis
  of what the initialization assigns, sorted by name so that
  `Body::property_named` and `Body::is_property` find one by binary
  search (`REQ-8530`). A superclass or `this(...)` constructor call is
  an `Expr::Call` recorded in `Body::constructor_delegations` with the
  class it constructs. The superclass arguments of an object literal
  belong to the expression that creates it.
- **Other Kotlin member bodies**: An accessor lowers with its parameters
  and, when it reads `field`, `Body::backing_field`. An enum entry
  lowers to the call of its enum's constructor, or to
  `Expr::NewAnonymous` when it has a class body. A secondary constructor
  lowers to the call it delegates to, then its block. A parameter's
  default value lowers in the scope of the parameters before it and
  itself, into `Body::param_defaults`, or
  `FunctionSignature::param_defaults` for a local or anonymous function.
  Named Kotlin context parameters lower to lexical bindings paired with
  their written types in `Body::context_params`, including those a
  property accessor inherits from its declaration. Local and anonymous
  functions retain the same representation in their own signature.
  Context parameters are independent of positional parameters and their
  defaults. An anonymous `_` context parameter keeps its type without a
  name. Legacy unnamed context receivers declare no parameter binding.
  `lower_kotlin_default` also lowers a caller-supplied parameter list in
  the enclosing function's scope, exposing the last default as the
  resulting body's root for prospective refactoring analysis. The
  operation is untracked and retains no syntax nodes across a query
  boundary.
- **Identifiers**: A name written in backticks lowers to the name
  between them (`vlie_parse_queries::identifier_name`), so `` `when` ``
  and `when` are one name to resolution.

### Anonymous and local classes

Each Java anonymous class or Kotlin object literal receives a canonical
`TypeId` minted by `local_anon_lookup::anonymous_class_type_id` with
`DeclOrigin::Anonymous { file, top_level, nesting, member_index, inner, anon_index }`
(`REQ-2604`), and each local class receives one from
`local_class_type_id` with `DeclOrigin::Local`.

- `AnonymousClassInfo` records `base_type`, `other_supertypes` (Kotlin
  multi-supertype object expressions), `diamond`, `qualified`,
  `declaration_site`, `methods` (`Box<[AnonMethodInfo]>`), and `bodies`
  (`InnerBodies { fields, initializers, properties, class_init, annotations }`,
  where `class_init` holds the range of each part of a Kotlin class's
  initialization and `annotations` that of each annotation
  `InnerMember::Annotations` lowers).
- `LocalClassInfo` records `name`, `declaration_site`, `methods`,
  `bodies`, `parent_local_index`, `parent_anonymous_index` (for member
  types inside local or anonymous classes), `type_params`, `superclass`,
  `interfaces`, and `kind`. Kotlin registration reads class header
  metadata through `kotlin_class_header_from_node` and visits nested
  member types on the lowerer's explicit stack. The full on-demand
  collector supplies members when a query needs them.
- A Java local enum's members come from its `ENUM_BODY`, any other
  class's from its `CLASS_BODY`.
- `local_anon_lookup.rs` extracts member items, fields, methods, nested
  types, and method type parameters
  (`DeclOrigin::InnerMethodTypeParams`) directly from the CST on demand,
  since `ItemTree` never descends into bodies and `vlie_def::type_decl`
  returns the error sentinel for `DeclOrigin::Anonymous` and
  `DeclOrigin::Local`.

### `InferenceResult` side tables

Defined in `crates/frontend/vlie-hir-queries/src/inference.rs`:

```rust
pub struct InferenceResult<'db> {
 pub expr_types: ExprTypeMap<'db>,
 pub call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub binding_types: SparseMap<BindingId<'db>, Type<'db>>,
 pub diagnostics: Box<[Diagnostic]>,
 extras: Option<Box<InferenceExtras<'db>>>,
}
```

Because `inference_cyclic` retains body results without an LRU
(`REQ-1065`), `InferenceResult<'db>` stays compact (`<= 128` bytes
inline, enforced by `inference_result_stays_compact` in
`tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs`):

- `ExprTypeMap<'db>` stores `Box<[Option<Type<'db>>]>` (4 bytes per
  slot) with trailing `None` entries trimmed and zero heap allocation
  when empty.
- `SparseMap<K, V>` and `SparseSet<K>` store sorted, deduplicated
  contiguous `Box<[(K, V)]>` and `Box<[K]>` slices keyed by
  `SparseKey::key_u32` (arena `RawIdx` or `u32`), binary-searched in
  `O(log n)` (fitting typical 0–32-entry bodies in 1–2 cache lines),
  allocating zero bytes when empty, keeping the last value on duplicate
  keys, and providing deterministic `PartialEq` for Salsa backdating.
- The rare side tables (`schema_sources` for compiler-plugin-produced
  schemas and their column sources, `contextual_integer_types` for
  Kotlin untyped integer constants whose contextual type differs from
  their standalone type, `dispatch_receiver_types` for selected Kotlin
  non-static member dispatch receiver types, `method_type_args`,
  `call_candidates`, a sparse map from a failed or ambiguous call to its
  owned candidate declaration IDs, `method_ref_resolutions`,
  `constructor_resolutions`, `delegated_constructors`,
  `type_ref_resolutions` stored as a sorted
  `Box<[(TypeRefSource<'db>, Type<'db>)]>` binary-searched by
  `TypeRefSource::sort_key` (expression IDs and the IDs of Java and
  Kotlin patterns with explicit types, including Java `SuperQualifier`
  and `ConstructorReference` entries whose resolved qualifiers supply
  enclosing-instance analysis), `type_names`, `self_recursive_calls`,
  `final_bindings`, `record_component_types`,
  `anonymous_creation_throws`, `anonymous_supertypes`,
  `serializable_functions`, `compound_assign_operators`,
  `assignment_value_types` for candidate capturing writes and writes in
  Kotlin member bodies, `capture_value_types` keyed by performing body
  and expression, `capture_in_place_closures`, `has_capture_candidates`,
  `operator_resolutions`, `update_setters`, `java_property_calls`,
  `ruled_out`, `captured_subjects` for Kotlin `when` subjects whose
  value has a captured type approximated by its bound, `when_coverage`,
  `java_exhaustive_switches`, `dead_normal_exits`,
  `null_only_elvis_operands`, `lambda_invocations`, `lambda_outcomes`,
  `nonlocal_loop_jumps`, `lambda_receivers`, `discarded_lambda_values`,
  `converted_lambda_params`, `class_facts`, `class_aliases`,
  `class_implicit_params`, `initializer_flow` for an anonymous
  initializer's attributed normal continuation, `smart_casts`,
  `value_callees`, `implicit_return_calls`, the sparse map from a Kotlin
  expression to the function or property body that supplies its implicit
  type, and `implicit_returns_read`, the Kotlin function and property
  bodies whose omitted types the walk reads, stored as a
  `Box<[FunctionLoc<'db>]>` deduplicated and sorted by interned id) live
  behind `extras: Option<Box<InferenceExtras<'db>>>`, stored as `None`
  whenever every table is empty and there are no capture candidates
  (`InferenceExtras::is_empty`, checked by `InferenceResult::new`), so a
  body that reads one implicit return type keeps the allocation alive on
  that table alone. `TypedFlow` (`inference/flow.rs`) exposes the
  attributed flow view over `InferenceResult` for downstream flow and
  CFG consumers.

The `constructor_resolutions` table holds the selected constructor's
`DefId` for Java and Kotlin constructor invocations. Kotlin implicit
default constructions record the class's `DefId` in `path_resolutions`.
`delegated_constructors` holds the constructor a Kotlin superclass or
`this(...)` call selects when overload selection picks one. Such a call
creates no instance, so only argument labels read it.

### HIR diagnostics

HIR lowering owns no structural or language-rule diagnostics
(`REQ-2624`). Java and Kotlin expression, statement, pattern,
local-class, and annotation-value lowering run iteratively on explicit
heap-backed task stacks (`lower_java/driver/` and
`lower_kotlin/driver/`), so lowering imposes no per-body recursion cap
and survives arbitrarily deep nesting on a 2 MiB default thread stack
(`REQ-9889`). `BodySourceMap::diagnostics` remains reserved for internal
lowering diagnostics and is drained by
`vlie_analysis::hir::hir_diagnostics`
(`crates/analysis/vlie-analysis/src/hir.rs`, also read by
`crates/tools/vlie-source-conformance-corpus/src/corpus/check/hir.rs`).
Jump-context checks (`J19001`–`J19005`, `K19001`–`K19002`), undefined
labels (`J06002`), empty `when` (`K22004`), and valueless `yield`
(`J01064`) live in `vlie-parse-queries` syntax analysis to avoid
duplicating CST checks, while resolved-call-aware Kotlin non-local jump
checks (`K19010`/`K19011` across a lambda) live in flow analysis.
Tolerating `Expr::Missing` for lowering diagnostics would hide real
lowering bugs behind unrelated diagnostics, so any cleanly parsed
construct without an HIR form is either rejected by syntax or semantic
checks or fixed as a lowering bug.

Lowering also walks the left spine of a left-associative operator chain
iteratively. The parser builds `a + b + c` as `((a + b) + c)`, so a
chain of `n` operands nests `n - 1` binary nodes down their first
children. `left_spine`
(`crates/frontend/vlie-hir-model/src/lower/util.rs`) collects that
spine, outermost first, for Java `BINARY_EXPR`
(`crates/frontend/vlie-hir-lower-java/src/lower/lower_java/driver/expr.rs`)
and Kotlin `KT_BINARY_EXPR`
(`crates/frontend/vlie-hir-lower-kotlin/src/lower/lower_kotlin/driver/expr.rs`),
so a chain of any length lowers in full (`REQ-9714`, `REQ-9889`) with
the exact left-to-right arena allocation order: the innermost left
operand, then each right operand before the `Expr::BinaryOp` node that
joins it, with each node mapped to its own syntax node, and the right
operand of a Java `&&` or `||` seeing the pattern variables its left
operand introduces when true or false (JLS 6.3.1.1, 6.3.1.2). A spine
node without a recognized operator ends the spine and lowers as an
ordinary operand, to `Expr::Missing`.

### `BodyOwner`, `body_sites`, and split inference dispatch

- **`FunctionLoc` and `BodyOwner`:** `FunctionLoc` stores
  `item_loc: Option<ItemLoc>` (`None` for file-scope annotation and
  script statement bodies) and `owner: BodyOwner` (`Member(u32)`,
  `Script`, `DefaultConstructor`, `ClassInit`,
  `Accessor { property, setter }`, or `Annotations(Annotated)`).
  `DeclOrigin::Anonymous` and `DeclOrigin::Local` carry `owner`
  alongside `top_level`, `nesting`, and `inner`.
- **`body_sites`:** A separate Salsa tracked query, for every address
  including a class initialization, records the Java and Kotlin site
  tables, read through `BodySites::java()` and `BodySites::kotlin()`
  (owned diagnostic ranges, offsets, names, type references, and the
  scope of each local class) on demand from the lowered body and CST, so
  `vlie-inference-bodies` holds zero `full_cst` dependencies and does
  not compete for `full_cst` LRU capacity. A search outward from a node
  for a range a site records, such as the block of a local declaration,
  ends at the lowered body. A declaration that no block of its body
  holds, such as the subject of a `when` in an expression body, records
  none, and its lexical scope alone bounds it. So a site holds no range
  of an outer body, and text added before a body leaves its sites equal.
  `KotlinSites::anonymous_supertype_arguments_in_body` records the
  ranges of superclass argument lists of object literals, indexed by
  `Body::anonymous_classes`, whose expressions see inherited classifiers
  without introducing an implicit instance receiver.
  `KotlinSites::qualifier_names` marks both simple names and selections
  written as a dot receiver, call callee, or callable-reference operand.
  Intermediate classifiers in a qualified chain retain their qualifier
  role while a classifier used as a value is checked for a companion
  object (`K06009`, `SPC-1570`). `KotlinSites::implicit_it` links each
  name `it`, and each call `it(..)`, `x.it(..)` or `x?.it(..)`, to the
  innermost lambda around it that is written without a parameter list
  (`ParameterlessLambda::Own`), and
  `KotlinSites::parameterless_lambda_around` gives the next one around
  such a lambda, a step counted as `scope_steps`. A link that leaves the
  body of a local or anonymous class's member is
  `ParameterlessLambda::Enclosing`, and `KotlinSites::class_lambda` of
  the declaring body links each class it declares to the innermost such
  lambda around the class, where the member's link goes on. Whether a
  lambda takes an implicit parameter depends on its expected type, so
  lowering declares no binding for `it` and inference reads the links
  (`SPC-0560`).
- **Inference dispatch:** `inference` routes cyclic-eligible bodies
  (those declaring local/anonymous classes, Kotlin members of those
  classes, or Kotlin expression bodies without declared return types) to
  fixpoint `inference_cyclic` (no LRU) and all other bodies to
  `inference_acyclic` (`lru = 128`) for first-stage inference. Kotlin
  capture completion uses uncapped `inference_complete` over the
  grounded first-stage results and revalidated member values (SPC-0540).

## Failure paths

- `SyntaxKind::ERROR` nodes lower via `alloc_expr_with_ptr` to
  `Expr::Missing` mapped to that node's `CstPtr` (`REQ-2606`,
  `REQ-7607`).
- A member access whose source selects no name, a `.` with no identifier
  after it or a keyword the parser reported in the identifier's place,
  lowers to `Expr::FieldAccess` with the name
  `vlie_hir_queries::MISSING_NAME` (`<missing>`), which no Java or
  Kotlin identifier spells: its receiver is lowered and inferred as
  written, and field-access inference gives the access the error type
  and reports no failed member lookup, as javac's parser gives such a
  selection its reserved error name (`REQ-4106`).
- A binary, unary, postfix, or Kotlin `in` expression whose operator
  token is absent lowers to `Expr::Missing` mapped to that expression's
  CST node, with no default operator substituted (`REQ-2607`); lowering
  checks the operator token before it lowers an operand, so no operand
  is left unreachable in the arena. Every `Expr::Missing` and
  `Pat::Missing` is allocated through `alloc_expr_with_ptr` /
  `alloc_pat_with_ptr` at the enclosing recovery node, so each carries a
  `CstPtr` in `BodySourceMap` (`REQ-7607`). A `Missing` that stands in
  for an absent child (an absent operand, body, receiver, or loop
  parameter) is recorded in `expr_map_back` / `pat_map_back` only,
  through `LoweringCtx::absent_expr` / `absent_pat`, so the forward
  `expr_map` / `pat_map` entry of that node stays with the expression
  that owns it, or with none, and position lookups such as completion
  scope never land on a stand-in; a `Missing` that is itself the result
  for its node (an `ERROR` node or an absent operator) also owns the
  forward entry. A present operator with an absent operand keeps the
  operator and lowers the operand to `Missing` at the parser's `ERROR`
  node, or, where the parser adds none (Java at end of file), at the
  enclosing expression's node. An absent basic `for` body has a
  backward-only recovery pointer at the loop statement, preserving the
  statement's forward owner. A recovered flat Java local declaration or
  try resource selects its initializer only from the syntax after `=`,
  leaving the declaration name, dimensions and type annotations outside
  the initializer. A recovered Java method reference selects its
  qualifier only from syntax before `::`; a name after that token
  remains its selected method. Java field selections and qualified calls
  similarly take their receiver from syntax before the selection dot. A
  recovered call with no written callee name has `MISSING_NAME` and
  keeps its argument list independent. A Java or Kotlin literal node
  without a recognized literal token lowers to `Missing`, with its
  recovery source pointer.
- A Kotlin function with a CST `ERROR` where a body is expected lowers
  to `Some(Expr::Missing)` mapped to that error node.
- Abstract, interface, native, `expect`, and Kotlin primary-constructor
  declarations lower with `body_expr: None` (`REQ-2605`).
- A declaration whose CST node cannot be located yields
  `empty_body_with_source_map` (`body_expr: None`).
- `validate_body` (`crates/frontend/vlie-hir-model/src/validate.rs`)
  checks arena index bounds, including the overflowing-literal side
  table (`REQ-2601`), and that `Body::safe_selector` recognizes every
  `Expr::SafeCall`'s `call` (`REQ-2603`): an `Expr::Call` or
  `Expr::FieldAccess` on the same receiver, or the call named `invoke`
  that `x?.(f)(a)` lowers to, whose receiver is the function `f` and
  whose first argument is `NotNullAssert(x)`. A call with another name
  or another first argument is a violation. Selector classification
  rejects an out-of-arena receiver or functional receiver.
  `lower_kt_safe_access_expr` always builds a `FieldAccess` on the
  receiver, so `a?.` with no member name lowers to `SafeCall` over a
  `FieldAccess` named `MISSING_NAME`; corpus checking
  (`crates/tools/vlie-source-conformance-corpus/src/corpus/check/hir.rs`)
  additionally verifies that `Expr::Missing` maps to a CST
  `SyntaxKind::ERROR` node.
