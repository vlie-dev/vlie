---
id: SPC-0620
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2700,
    REQ-2701,
    REQ-2702,
    REQ-2703,
    REQ-2704,
    REQ-2721,
    REQ-2722,
    REQ-2723,
    REQ-2724,
    REQ-2725,
    REQ-2726,
    REQ-2727,
    REQ-2728,
    REQ-2729,
    REQ-2730,
    REQ-2733,
    REQ-2734,
    REQ-2735,
    REQ-2736,
    REQ-6893,
    REQ-6895,
    REQ-6897,
    REQ-7170,
    REQ-7171,
    REQ-7551,
    REQ-7555,
    REQ-7556,
    REQ-7900,
    REQ-8452,
    REQ-8453,
    REQ-8580,
    REQ-8581,
    REQ-8583,
    REQ-8585,
    REQ-8587,
    REQ-8589,
    REQ-9306,
    REQ-9729,
    REQ-9730,
    REQ-9731,
    REQ-9732,
  ]
---

# Control-flow graph, dataflow, and flow diagnostics (vlie-cfg-queries)

## Status

| Aspect                                                                                                                   | State                                              | Owning crates / modules                                                                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| CFG builder, bit-vector worklist dataflow, liveness, dominators, SSA                                                     | Implemented (`Dominators`, `SsaForm` library-only) | `crates/analysis/vlie-cfg-model/src/{cfg,builder,dataflow,bitset,dominators,ssa,liveness,reachability,dot}.rs`                                                                                                                                                |
| Java flow analysis (JLS 14.22, 16, blank `final` fields, captures, TWR, switch exhaustiveness)                           | Implemented                                        | `crates/analysis/vlie-cfg-model/src/definite_assignment.rs`, `crates/analysis/vlie-cfg-queries/src/{flow_diagnostics,effective_finality,field_init,initializers,exhaustiveness,exhaustiveness/java,exhaustiveness/java_types,try_resources,unused_locals}.rs` |
| Kotlin flow analysis (uninitialized locals, `val` reassignment, `tailrec`, non-local jumps, unreachable, missing return) | Implemented for every Kotlin body                  | `crates/analysis/vlie-cfg-queries/src/{kotlin_flow,kotlin_jumps}.rs`                                                                                                                                                                                          |
| Shared Java/Kotlin flow queries (single-write locals/fields, collection mutation, nullability flow)                      | Implemented for Java and Kotlin bodies             | `crates/analysis/vlie-cfg-queries/src/{single_write,collection_mutation,nullability_flow}.rs`                                                                                                                                                                 |

## Scope

`vlie-cfg-queries` materializes the structural HIR flow graph and
explicit typed flow facts as a basic-block graph (`Cfg`). It adds the
operations and exceptional edges needed for reachability, definite
assignment, possible assignment and liveness, provides library-only
dominators and SSA, checks Java switch exhaustiveness and blank `final`
field initialization, and exposes the Salsa-tracked `flow_diagnostics`
and `file_flow_diagnostics` queries.

The three stages share one structural plan. HIR computes the cached
`flow_skeleton` without types (`SPC-0610`). Type inference builds
persistent value facts and specializes flow by typed branch coverage,
non-completing values and invocation kinds (`SPC-0540`, `SPC-0560`). The
diagnostic builder materializes basic blocks from the typed edge view of
that plan (`REQ-2700`). `vlie-inference-bodies` never depends on
`vlie-cfg-queries` (`REQ-7900`). `builder.rs` reads `TypedFlow` and
explicit side inputs: constant values (`BodyConstants`), Java uncovered
switch groups and the Kotlin compound-assignment rebinding predicate
(`assignment_rebinds(assignment, binding)`). The final stage keeps
checked-exception type checking in `infer_body` (`SPC-0650`) and
over-approximates exceptions for dataflow. `flow_diagnostics` reads
`InferenceResult` to supply those explicit inputs and checks resolved
calls, Lombok `val` finality and `tailrec` self-calls.

| Stage           | Owner                                                                  | Purpose                                                                                                                   |
| --------------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Structural flow | `vlie_hir_queries::flow::flow_skeleton`                                | Evaluation order, branches, loop and jump ownership, callable boundaries and cleanup routes                               |
| Typed flow      | `vlie-inference-bodies::InferenceFlow`, `InferenceResult`, `TypedFlow` | Persistent smart-cast facts and typed edges specialized by normal exits, match coverage and lambda invocation bounds      |
| Diagnostic flow | `vlie-cfg-queries`                                                     | Basic blocks and operations for definite assignment, finality, captures, reachability, exhaustiveness and non-local jumps |

Smart casts live in the `RefinementGraph` of `vlie-inference-bodies`'s
forward walk (`REQ-2733`) because expression-local type refinements are
needed before member calls on narrowed values are typed. The structural
HIR `flow_skeleton` supplies pre-resolution path information to capture
analysis. Inference nodes hold persistent `FlowFacts`, mark incoming
edges dead and derive joins from graph points. The graph owns pending
branch, loop and exception edges and the safe-call result node pairs.
The flow diagnostic builder reads the attributed edges published by
inference through `typed_successors`. A Kotlin expression producing its
own non-null `Nothing` value evaluates its operands, emits its operation
and ends the block with a throw edge to the active handler or exit.
Control wrappers and structural jumps already own their exits, so they
add no further typed throw. Its lexical successor is dead, preserving
Kotlin's assignment state for unreachable code. The typed exit set
excludes calls with unresolved receiver types and calls with resolved
non-local loop jumps through their lambdas. The latter retain their jump
routes. A do-while loop uses the generic loop body and step
representation, so it accepts a recovered or non-block body without
requiring a specific synthetic block shape.

## Boundary

```rust
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_flow_graph<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Arc<Cfg<'db>>>;

#[salsa::tracked(returns(clone), lru = 128)]
pub fn flow_diagnostics<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[Diagnostic]>;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_flow_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]>;

#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn single_write_analysis<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<SingleWriteResult<'db>>;

#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn collection_mutation_analysis<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<CollectionMutationResult<'db>>;

#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn nullability_flow<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<NullabilityFlowResult<'db>>;
```

- `body_flow_graph` in
  `crates/analysis/vlie-cfg-queries/src/flow_body.rs`,
  `flow_diagnostics` and `file_flow_diagnostics` in
  `crates/analysis/vlie-cfg-queries/src/flow_diagnostics.rs`,
  `not_effectively_final_locals` in
  `crates/analysis/vlie-cfg-queries/src/effective_finality.rs`,
  `single_write_analysis` in
  `crates/analysis/vlie-cfg-queries/src/single_write.rs`,
  `collection_mutation_analysis` in
  `crates/analysis/vlie-cfg-queries/src/collection_mutation.rs`, and
  `nullability_flow` in
  `crates/analysis/vlie-cfg-queries/src/nullability_flow.rs` are the
  `#[salsa::tracked]` queries in `vlie-cfg-queries`. The materialized
  graph has the same 128 base memo capacity as the flow diagnostics and
  scales with `vlie_cfg_queries::set_memo_capacity`. Other entry points
  take explicit inputs and remain plain functions.
- `not_effectively_final_locals(db, func)` returns the locals and
  parameters of a Java body that aren't effectively final (JLS 4.12.4):
  those `not_effectively_final` finds in the body's graph and those a
  method of an anonymous or local class declared in it assigns. It is
  empty for a Kotlin body and for a declaration with no body. A `final`
  local is judged like any other, so a caller reads the declared
  modifier from the binding. Semantic tokens read it (`SPC-0320`).
  `flow_diagnostics` and this query read one judgement,
  `effective_finality::Reassigned`, so the editor and the diagnostics
  can't judge a write differently. It holds the writes in the body and
  its lambdas (`in_body`) and, with those of the classes declared in the
  body, every write (`anywhere`, the query's value). The inner-class
  check reads `anywhere`. The lambda and resource-variable checks report
  from `in_body`: for a local only a class assigns, javac reports
  `J21007` at the assignment alone (`REQ-9783`).
- `single_write_analysis(db, func)` returns `SingleWriteResult` with
  `single_write_locals` (locals and parameters of the body and its
  nested lambdas assigned once on every normal-completion path where
  declared and never written when possibly already assigned, excluding
  writes from nested lambdas or Java inner/anonymous classes and
  ignoring Kotlin mutating `CompoundAssignOperator::Assign` updates) and
  `single_write_fields` (fields and properties whose completed
  `CfgOp::Store` writes assign them once on every normal-completion path
  of the body and never twice, via read-modify-write, inside any
  `Expr::Loop`, or inside a lambda).
- `collection_mutation_analysis(db, func)` returns
  `CollectionMutationResult` classifying locals and parameters whose
  inferred type is a `List`, `Set`, or `Map` (or subtype thereof via
  `vlie_inference_bodies::parameterized_supertypes` and an iterative
  cycle-guarded intersection walk) into `CollectionKind` and recording
  `mutated_locals` that receive resolved mutating method calls (checked
  against `InferenceResult::call_resolutions`, collection/iterator
  owner, and signature arity, including safe calls and resolved live
  view/iterator chains), resolved indexed writes (`c[k] = v` via
  `operator_resolutions_of` at `CfgOp::Store`), or resolved Kotlin
  mutating compound assignments (`CompoundAssignOperator::Assign` or
  `operator_resolutions_of` `plusAssign`/`minusAssign`) on reachable
  paths of the body, nested lambdas, or Java and Kotlin inner/anonymous
  class CFGs whose creation site is reachable.
- `nullability_flow(db, func)` returns `NullabilityFlowResult` mapping
  each reachable local read expression (`ExprId`) in the body and its
  nested lambdas to a five-state `FlowNullability` lattice value
  (`Bottom`, `NotNull`, `AlwaysNull`, `Unknown`, `Nullable`) alongside
  `use_bindings`. It runs an edge-sensitive forward pass over
  `dataflow::solve`, narrowing along `== null`, `!= null`,
  `instanceof`/`is`/`!is`, safe-call (`?.`), and elvis (`?:`) branch
  edges, `!!` assertions, and `InferenceResult` smart-cast narrowings,
  iteratively evaluating Elvis fallback chains, propagating
  `called_in_place` callback and `NestedExit` effects while
  conservatively widening mutable captures written by non-in-place
  lambdas, joining duplicated `finally` copies, and preserving narrowed
  states across non-in-place lambda captures only for
  `single_write_locals`.
- Per-body Salsa queries (`flow_diagnostics` (`REQ-8585`),
  `not_effectively_final_locals`, `single_write_analysis`,
  `collection_mutation_analysis`, and `nullability_flow`) share the
  cached `body_flow_graph` CFG and recompute independently so downstream
  consumers pay only for the analysis they request. Editing one function
  body invalidates that function's queries; edits that preserve byte
  offsets keep preceding and same-length-offset bodies cached, whereas
  length-changing edits shift byte ranges in downstream `BodySourceMap`s
  and cause downstream `function_body` and per-body flow queries to
  recompute.
- `file_flow_diagnostics` enumerates
  `vlie_hir_queries::file_functions(db, file)` chained with
  `vlie_hir_queries::file_field_initializers(db, file)`, computes each
  body independently (`REQ-2734`), and for Java appends
  `field_init::java_field_init_diagnostics(db, file)` and
  `initializers::java_initializer_diagnostics(db, file)`.
- `set_memo_capacity(db, budget)` scales the LRU capacities of
  `body_flow_graph`, `file_flow_diagnostics`, `flow_diagnostics`,
  `not_effectively_final_locals`, `single_write_analysis`,
  `collection_mutation_analysis`, and `nullability_flow`, each 128 by
  default.

## Behaviour

### Crate layout

| Module                                             | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lib.rs`                                           | Public exports for CFG types, builder, dataflow solver, analyses, dominators/SSA, exhaustiveness, and Salsa flow queries.                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `cfg.rs`                                           | `Cfg`, `BasicBlock`, `BasicBlockId`, `CfgOp`, `Terminator`, `NestedGraph`, `Traversal`, `rpo`/`po`/`traversal` walks.                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `builder.rs`                                       | `cfg`, `cfg_with_flow`, and `kotlin_cfg` materialize typed edges and shared structural instructions, add dataflow operations, route exceptions and finally continuations, fold constants, carry Kotlin dead edges after jumps, and build nested lambda graphs.                                                                                                                                                                                                                                                                                              |
| `bitset.rs`                                        | Fixed-width `BitSet` for dataflow lattice states: a tree of `u64` words that shares unchanged subtrees between sets cloned from one another, keeps them shared through an operation that changes nothing, and holds a subtree of equal bits as one node (`REQ-8530`).                                                                                                                                                                                                                                                                                       |
| `dataflow.rs`                                      | Generic forward/backward worklist `Analysis` trait (with optional forward `edge_transfer` refinement) and `solve` engine (10,000-round cap).                                                                                                                                                                                                                                                                                                                                                                                                                |
| `single_write.rs`                                  | `single_write_analysis` Salsa query (`SingleWriteResult`) tracking single-write locals, parameters, and fields for Java and Kotlin bodies.                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `collection_mutation.rs`                           | `collection_mutation_analysis` Salsa query (`CollectionMutationResult`, `CollectionKind`) identifying `List`/`Set`/`Map` locals and mutating calls/operators for Java and Kotlin bodies.                                                                                                                                                                                                                                                                                                                                                                    |
| `nullability_flow.rs`                              | `nullability_flow` Salsa query (`NullabilityFlowResult`, `FlowNullability`, monotone `NullabilityState { normal, exception }` splitting normal and exceptional exits so mid-block null writes before throwing calls remain visible in `catch` blocks) tracking per-use local nullability across branches, narrowings, loops, `try`/`finally`, and lambdas for Java and Kotlin bodies.                                                                                                                                                                       |
| `definite_assignment.rs`                           | Forward intersection definite assignment (`DefiniteAssignment`), forward possibly-assigned / unassignment tracking with bottom-up `CallbackSummaries`, `definite_assignment_with_lambdas`, `final_write_violations`, `not_effectively_final`, `unassigned_at_exit`, `unassigned_at_normal_completion`.                                                                                                                                                                                                                                                      |
| `reachability.rs`                                  | Iterative DFS `reachable_blocks`, `unreachable_blocks`, `unreachable_code` and `never_run_exprs` (accounting for duplicated `finally` blocks via `expr_copy_blocks`).                                                                                                                                                                                                                                                                                                                                                                                       |
| `flow_body.rs`                                     | `body_flow_graph` (cached materialized graph), `body_cfg` (explicit-input materialization), and `FlowBody::prepare` and pass methods for timing a body’s graph, definite assignment, Java capture diagnostics, liveness and reachability independently.                                                                                                                                                                                                                                                                                                     |
| `unused_locals.rs`                                 | Chooses liveness candidates and maps `LivenessResult` to `J50002`/`J50003` and `K29001`–`K29004`, for `flow_diagnostics`.                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `field_init.rs`                                    | `java_field_init_diagnostics`: Java blank `final` field initialization across static initializers, constructors, default constructors, processor-plugin constructors, and local/anonymous classes (JLS 8.3.1.2, 16.9).                                                                                                                                                                                                                                                                                                                                      |
| `initializers.rs`                                  | `java_initializer_diagnostics`: javac's liveness across each Java class's initializers, `J20002` and the `J20001` of the initializer after a dead one (JLS 8.6, 8.7, 14.22).                                                                                                                                                                                                                                                                                                                                                                                |
| `exhaustiveness.rs`                                | `SwitchCoverage` reads the inference result’s switches that must be exhaustive and computes colon-form switch expressions that miss a value; `collect_exhaustiveness` reports Java switch diagnostics (`J22001`, `J22002`). `exhaustiveness/java.rs` and `exhaustiveness/java_types.rs` implement Java pattern-set coverage across nominal, local, anonymous, captured, multi-bound type-parameter, and intersection selectors and record columns with companion-bound castability filtering and a bounded matrix worklist (`MAX_COVERAGE_WORK = 100_000`). |
| `try_resources.rs`                                 | Java try-with-resources diagnostics: `J21010` (`TryResourceNotEffectivelyFinal`), `J32003` (`ExplicitCloseOfTryResource`), and `J32004` (`UnusedTryResource`).                                                                                                                                                                                                                                                                                                                                                                                              |
| `flow_diagnostics.rs`                              | Salsa queries `flow_diagnostics` and `file_flow_diagnostics`, `set_memo_capacity`, and Java diagnostic collection.                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `kotlin_flow.rs`                                   | Kotlin diagnostic collection over the CFG: `K11010`, `K20001`, `K20003`, `K21001`, `K21002`, `K22006` for a `when` with a subject, and `K29001`–`K29004` through `unused_locals.rs`.                                                                                                                                                                                                                                                                                                                                                                        |
| `kotlin_jumps.rs`                                  | The walker of Kotlin jumps out of lambdas and functions (`K19009`–`K19011`, `K20002`, `K27013`).                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `liveness.rs`, `dominators.rs`, `ssa.rs`, `dot.rs` | Backward liveness over a body and its lambdas (`liveness`), library-only Cooper-Harvey-Kennedy dominators and Cytron dominance frontiers (`Dominators`, `DominanceFrontiers`), iterative-stack SSA (`SsaForm`), and DOT graph rendering.                                                                                                                                                                                                                                                                                                                    |
| `counters.rs`                                      | Telemetry counters (`CFGS_BUILT`, `BASIC_BLOCKS`, `FLOW_BODIES`, `FLOW_BLOCK_VISITS`, `FLOW_STATE_WORDS`) and `flush_state_work`.                                                                                                                                                                                                                                                                                                                                                                                                                           |

The Java field-initialization pass within `file_flow_diagnostics`
creates one `vlie_hir_queries::JavaFieldInitLowering` context per file
(SPC-0610). Its declaration table serves every initialization kind of
each top-level and member class, as well as the pass over local and
anonymous classes. Each resulting body is checked by the shared flow
engine.

### CFG representation

Defined in `crates/analysis/vlie-cfg-model/src/cfg.rs`. Every Java or
Kotlin body lowers to an arena-backed basic-block graph
(`la_arena::Arena<BasicBlock>`, `SmallVec<[CfgOp; 4]>`, explicit
`Terminator`) with a unique `entry` block and unique `exit` block
(`REQ-8580`). Edges are implicit in `Terminator` and
`BasicBlock::exception` (with no `petgraph` dependency), and
`predecessors` are precomputed once at `CfgBuilder::finish`. A Kotlin
graph also has dead edges: `BasicBlock::dead_successor` runs from the
block a jump (`return`, `throw`, `break`, `continue`) ends to a dead
block of its own, and `Cfg::dead_predecessors` holds the reverse,
precomputed at `finish`. Lowering continues in that dead block with
whatever follows the jump: the rest of the expression that holds it,
then the next statement. Where paths join, the dead block continues to
the join like any other, so the code after a `when` whose every arm
jumps joins the dead successors of all those jumps, while a join that a
completing path reaches stays live. A loop's constant condition has a
dead edge too, to the exit it never takes. A dead edge carries the
block's end state into the dead code, as kotlinc's control-flow graph
keeps it, and is no control flow (see the worklist solver below).
`Cfg::display` prints it as `dead -> bbN`, and `Cfg::to_dot` as a dashed
edge. An arena-backed basic-block graph is chosen over a flat
instruction array for extensibility, per-block debuggability and DOT
rendering, and alignment with `rustc`/`rust-analyzer` patterns,
accepting slightly higher per-block allocation.

```rust
pub struct Cfg<'db> {
 pub blocks: Arena<BasicBlock<'db>>,
 pub entry: BasicBlockId<'db>,
 pub exit: BasicBlockId<'db>,
 pub predecessors: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>>,
 pub dead_predecessors: FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>>,
 pub expr_block_map: FxHashMap<ExprId<'db>, BasicBlockId<'db>>,
 pub expr_copy_blocks: FxHashMap<ExprId<'db>, SmallVec<[BasicBlockId<'db>; 1]>>,
 pub locals: Arc<[BindingId<'db>]>,
 pub params: Box<[usize]>,
 pub declared_with_value: Arc<FxHashSet<BindingId<'db>>>,
 pub switch_arm_blocks: Box<[(ExprId<'db>, ExprId<'db>)]>,
 pub switch_no_result: Box<[ExprId<'db>]>,
 pub nested: Box<[NestedGraph<'db>]>,
 pub lambda_body: bool,
 pub nonlocal_exits: Box<[(ExprId<'db>, BasicBlockId<'db>)]>,
}

pub struct BasicBlock<'db> {
 pub ops: SmallVec<[CfgOp<'db>; 4]>,
 pub terminator: Terminator<'db>,
 pub exception: Option<BasicBlockId<'db>>,
 pub dead_successor: Option<BasicBlockId<'db>>,
}

pub enum CfgOp<'db> {
 Read(BindingId<'db>, ExprId<'db>),
 Write(BindingId<'db>, ExprId<'db>),
 Store(ExprId<'db>),
 Expr(ExprId<'db>),
 Vacuous,
 Declare(BindingId<'db>),
 Unassign(BindingId<'db>),
 Nested(u32),
 NestedExit(u32, ExprId<'db>),
}

pub enum Terminator<'db> {
 Goto(BasicBlockId<'db>),
 Branch { condition: ExprId<'db>, then_block: BasicBlockId<'db>, else_block: BasicBlockId<'db> },
 Switch { scrutinee: ExprId<'db>, arms: Box<[(Option<PatId<'db>>, BasicBlockId<'db>)]>, default: Option<BasicBlockId<'db>> },
 Return { exit: BasicBlockId<'db> },
 Throw { target: BasicBlockId<'db> },
 Unreachable,
}
```

`locals` lists every binding of the body in arena order, so a tracked
local's bit index is its arena index (`Cfg::local_idx`), and
`declared_with_value` holds the locals their declaration assigns. A
body's graph and the graphs of its lambdas share one `locals` list and
one `declared_with_value` set, so building a nested graph copies neither
(`REQ-8530`). The builder, the capture collector and flow diagnostics,
the `try` resource checks (`J32003`, `J32004`) included, resolve a
local's name through the body's scope index (`BodyScopes::local_named`,
`SPC-0610`).

### CFG construction and exception modeling

`cfg_with_flow` and `kotlin_cfg`
(`crates/analysis/vlie-cfg-model/src/builder.rs`) materialize basic
blocks from the `TypedFlow` view of the attributed graph. Its successors
determine switch default bypasses, dead normal exits, null-only Elvis
bypasses and lambda invocation, continuation and repeat edges
(`REQ-8581`). An Elvis whose non-null bypass is closed materializes only
its fallback as a reachable successor, retaining a dead continuation for
recovery and assignment analysis. A postponed left operand closes the
bypass upon completion if the whole expression has non-null `Nothing`.
The compound-assignment predicate supplies the selected operation
semantics. The public `cfg` entry point for raw synthetic HIR constructs
the same structural graph with `FlowSkeleton::of_raw_body`. The ordinary
body query supplies its memoized skeleton. `body_flow_graph` is the
tracked third-stage query. It caches the materialized blocks in
`Arc<Cfg>` for Java and Kotlin diagnostics and HIR checks through
`HirContext::cfg`. `body_cfg` constructs the structural graph of the
supplied body and uses its supplied inference result to specialize the
edges. For Java it evaluates the supplied body's constants, while the
ordinary body query reads the cached constant evaluator. The `FlowBody`
preparation API continues to support independent pass timing. The
builder takes `BodyScopes` because raw HIR lowers local reads and writes
as `Expr::Path` rather than `Expr::LocalRef`. Kotlin variable paths skip
local function bindings using the body's source map, so a same-named
property does not become a write to the function binding. Although
`crates/analysis/vlie-cfg-queries/Cargo.toml` depends on
`vlie-inference-bodies` for `flow_diagnostics` and exhaustiveness,
module discipline keeps `builder.rs` free of `InferenceResult`, passing
the typed edge view and operation inputs explicitly. Structural jump
targets and return routes are owned by `FlowSkeleton` and its
`FlowTransfer` instructions. `lower_control` reads those shared
instructions to dispatch branches, loops, matches, callables, cleanup
regions and abrupt transfers. Physical block ports correspond to
structural points for region entry, exit, branch outcomes, match
alternatives and cleanup routes. Typed successors select the edges
between these ports. `FlowTransfer::finally_clauses` provides the
crossed cleanup regions for each jump, including `yield`. Ordinary
expression evaluation adds the dataflow operations.

`CfgBuilder` drives materialization with one heap-backed LIFO worklist
(`REQ-2903`, `REQ-9889`). Tasks carry arena IDs, operands to visit, and
the blocks where execution enters or continues. Match, try, and
finally-routing tasks hold their continuation state in boxes. A
compile-time assertion caps each task at 64 bytes. An expression or
statement finishes before its continuation task runs. Branches,
handlers, and lambda graphs each start at their own entry. Join tasks
consume the completed paths in order, and scope exit tasks restore loop,
label, switch, handler, and finally frames even after divergence. The
builder materializes the structural graph at any nesting depth its
arenas represent. A default-stack test in
`tests/crates/vlie-cfg-tests/tests/it/cfg.rs` checks that the deepest
assignment and the code after it remain reachable.

| HIR construct                                   | CFG lowering                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Expr::If`                                      | `Branch` terminator to then/else/join blocks; folds constant conditions for `Body::loop_condition_tests` (`REQ-2701`) and emits `CfgOp::Vacuous` on untaken constant branches of source `if`s so reachability keeps both branches (`REQ-2702`) while definite assignment honors JLS 16.1.1 (`REQ-9729`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `Expr::Loop`                                    | Header/body/exit blocks, and a block for `step` that the end of the body and every `continue` go to before the header; without a step they go to the header (`REQ-6893`). Captures a label only when the labeled statement is the loop itself (`REQ-2703`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `Expr::Assert`                                  | A `Switch` to the condition or past the statement, since a run without assertions evaluates nothing, then a `Branch` past the statement or to the message, which ends in a `Throw`. What the condition assigns isn't definitely assigned after it (JLS 16.2.10, `REQ-6895`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `Expr::Block` with label                        | Pushes `LabeledBlockFrame` so `break label` exits past it (`REQ-2704`); `continue` never targets a block.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `Expr::Match`                                   | Each `Pat::Literal` lowers as an expression before bindings and guards. Java materializes the structural dispatch to selected label groups through a `Switch`. Once a group is selected its label operands are evaluated and only its guard can fail. Kotlin materializes sequential tests and their distinct outcomes, carrying a failed test’s effects into the next condition and skipping remaining alternatives on success. A misplaced `else` keeps its rejection edge to following arms live for recovery, while the match remains exhaustive. The structural fallthrough edge connects the end of a colon-form arm directly to the next arm body. It bypasses the next pattern test and guard. The typed `MatchMiss` edge determines whether the default bypass is live (`REQ-9730`, `REQ-6601`), keeping `MatchMiss` live for empty Java switch statements under JLS 14.22 even when the selector type makes the switch enhanced. The builder tracks `switch_arm_blocks` and `switch_no_result` for Java switch expressions, whose value comes from `yield`; a Kotlin `when` used as an expression has the graph of one that isn't. A Java switch statement's group locals are in scope from its entry, which emits `CfgOp::Unassign` for each, resetting its assignment state without declaring it (JLS 16.2.9). A Kotlin `when` is no `break` target, so a `break` in an arm leaves the enclosing loop; its continuation joins the arms that complete, and when none does it joins only the dead successors of the arms' jumps, and is dead. |
| `Expr::Break` / `Continue` / `Return` / `Yield` | Materializes the abrupt transfer of the shared `FlowControl::Jump`, running its crossed finally regions innermost-first before the target (`REQ-9306`). A return ends at its body or lambda exit, a yield reaches the join of the owning switch expression by its structural target, and loop and labeled jumps use their structural targets. A jump with no resolved target ends in `Unreachable`. Attributed recovery targets of invalid Java jumps across switch expressions remain available to reachability and assignment analysis. Java jumps have no normal continuation; Kotlin jumps carry a dead lexical successor for assignment analysis.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `Expr::Throw`                                   | `Throw` edge to innermost exception handler or `cfg.exit`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `Expr::Try`                                     | Starts with an empty entry block carrying `BasicBlock::exception` to the innermost handler (`catch` dispatch or exceptional `finally`), and every block inside the `try` region inherits that `exception` edge so handlers meet the pre-try state with every in-try state regardless of calls (`REQ-9731`, `REQ-2736`). `CatchClause::exception_types` is ignored (`REQ-8589`). `finally` is duplicated for normal, exceptional, and abrupt exits, recording duplicate blocks in `expr_copy_blocks`. In the exceptional copy of a `finally` that closes a resource (`Expr::Try::resource`), what the close throws goes to the same re-raise as its normal end, since it is suppressed (`REQ-6897`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `Stmt::Let`                                     | Emits `CfgOp::Declare(binding)` (resetting assignment state on each loop iteration) followed by `CfgOp::Write` when initialized.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `Expr::Lambda`                                  | Builds a nested `Cfg` in `Cfg::nested` (`lambda_body: true`) sharing the enclosing body's local indices and emits `CfgOp::Nested(idx)` at the lambda site (`REQ-9732`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `Expr::MethodRef`                               | Lowers its receiver, when it has one, as a unary operand, so `local::m` reads `local` where the reference appears (JLS 15.13.3); a reference with no receiver is a leaf. An `Expr::ClassRef` of an expression reads it the same way.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `Expr::Assign`                                  | A local target is written after the right-hand side. Any other target, such as an array element or a field, lowers its subexpressions before the right-hand side (JLS 15.26.1).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `Expr::SafeCall` / `Expr::Elvis`                | Lowers the tested operand once, then a `Branch` on it runs the selector or the fallback or skips it. The selector evaluates its arguments and itself, not the tested receiver again. The selector of `x?.(f)(a)` evaluates the function `f`, then its first argument, the non-null assertion of the tested `x`, then the other arguments and the call.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `Expr::New` / `Expr::Call`                      | A qualified creation lowers its outer instance before its arguments (JLS 15.9.4). A Kotlin call whose selected callee is a local callable value reads that local after its receiver and before its arguments. The inference result supplies the selected value binding.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `Expr::CompoundAssign`                          | Reads the target before the right operand. Java always writes the local. In Kotlin, the local is written when inference selected the value operator (`plus`, …), and not when it selected the assignment operator (`plusAssign`, …), which mutates the receiver. With no selection recorded, a `var` is written and a `val` isn't.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `Expr::Missing`                                 | Lowered as an inert `CfgOp::Expr` leaf; a malformed `Stmt::Let` initializer emits `CfgOp::Write`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |

Key CFG lowering invariants and trade-offs:

- **Constant folding scope**: For `Expr::If`, the builder folds a
  constant condition to a single edge only when the expression appears
  in `Body::loop_condition_tests`. A constant-true loop has no normal
  exit, and a source `if` retains both branches for conditional
  compilation (JLS 14.22). The condition task propagates folding through
  `!` and tests the whole `&&` or `||` for constancy without folding
  either operand separately. Short-circuit expressions in value position
  evaluate their operands before a caller wires the resulting
  continuation. The side table marks the exit tests that HIR loop
  desugaring synthesizes.
- **Label identity and loop-vs-block targeting**: Labeled jumps match by
  HIR `LabelId` identity rather than label name, keeping scope and
  shadowing resolution inside `vlie-hir-queries` rather than
  `vlie-cfg-queries`. Java lowering passes `pending_label` only when the
  immediate labeled statement is a loop (`while`, `do-while`, `for`,
  `for-each`), clearing it otherwise so a loop nested inside a labeled
  block (`outer: { for (...) { break outer; } after; }`) never steals
  the block's label and misleads reachability or definite assignment
  (`REQ-2703`, `REQ-2704`). Because `Expr::Match` carries no label in
  HIR, a labeled `switch` uses the `Expr::Block` / `LabeledBlockFrame`
  path; unlabeled `break` compares a shared monotonic `seq` across
  `loop_stack` and `switch_break_stack`, to which only a Java switch
  statement pushes a frame. Introducing a unified labeled-statement HIR
  node would remove `pending_label` and merge the loop and block label
  paths.
- **Over-approximated exception edges**: Exception edges route to the
  innermost handler without reading `CatchClause::exception_types` or
  `throws` clauses because over-approximation is the sound direction for
  definite assignment and unassignment (handlers see every path where a
  later write may not have run), keeps `cfg` independent of
  `InferenceResult` (`REQ-2700`), and handles malformed catch clauses
  lacking an exception type (`REQ-8589`) with no separate recovery path.
  Consequently, precise `throws` and checked-exception checking
  (`J23001`, `J23003`, `J23004`) runs against type inference in
  `vlie-inference-bodies/src/walk/checked.rs` (`SPC-0650`) rather than
  over the CFG, and any flow diagnostic needing type-precise exception
  routing (such as unreachable catch clauses by exception type) cannot
  rely on the over-approximated CFG.
- **Duplicated `finally` routing**: `lower_transfer` reads
  `FlowTransfer::finally_clauses` from the structural jump instruction
  and selects the crossed materialization frames.
  `route_through_finally` materializes those copies innermost-first with
  continuation tasks. A copy runs in the handler and jump-target scopes
  recorded at entry to its `try` (JLS 14.20.2). The route suspends the
  current `finally` frame and any handlers, loops, switch breaks,
  labeled blocks, or switch joins inside the protected region. A jump
  from the copy can target an enclosing construct or run an enclosing
  `finally`. The routing task restores the suspended frames before
  resuming materialization, including when a copy diverges. Each abrupt
  exit can create a copy per pending `finally` body it leaves.
  Reachability checks every copy through `expr_copy_blocks`, and
  per-binding diagnostics deduplicate by source position.
  `tests/crates/vlie-cfg-tests/tests/it/cfg.rs` checks the reachability
  of copies entered by a return or break and the routing of a return
  from an inner `finally` through its enclosing `finally`.
  `YieldRunsFinallyIsClean.java` checks that the assignment facts from
  one or more crossed cleanup copies reach the switch result after a
  `yield`.

### Dataflow framework, dominators, and SSA

- **Worklist solver (`dataflow.rs`)**: `Analysis<'db>` defines `State`,
  `DIRECTION` (`Forward` or `Backward`), `initial_state`, `bottom`,
  `merge`, `shares`, `has_edge_transfer`, `edge_transfer`, `transfer`,
  which also receives the state of the block's exception handler in a
  backward analysis, and `follows_dead_edges`, `false` unless the
  analysis overrides it. Local reads and writes are lowered into
  `CfgOp::{Read, Write, Declare, Unassign}` per basic block so dataflow
  analyses never re-walk HIR. `solve` iterates over every block of the
  graph, the unreachable ones included (`REQ-7551`), in the order
  `Cfg::traversal` gives: a postorder from `entry` (which records the
  reachable set), following dead edges, then from each remaining block
  with no predecessors in arena order, then from any block still
  unvisited (a cycle no root reaches); a forward analysis walks its
  reverse, a backward one walks it as is. Each round visits the blocks
  with an input state that changed since their last visit, so a graph
  without a loop is visited once, and a run of predecessors that share
  one state (`Analysis::shares`) is merged once (`REQ-8530`). The entry
  block starts from `initial_state`. Any other block merges its
  predecessors' exit states, a reachable block only its reachable
  predecessors, so dead code never changes a live join; an unreachable
  block also merges the exit states of its dead predecessors when the
  analysis follows dead edges. A block with neither starts from
  `bottom`, the vacuous state (every variable definitely assigned and
  none possibly assigned, JLS 16), so Java dead code reports only what
  it alone causes. Only the Kotlin builder (`builder::kotlin_cfg`)
  records dead edges. `DefiniteAssignment` and `PossiblyAssigned` follow
  them, so Kotlin dead code is checked from the state its jumps leave,
  as kotlinc does: a read of a non-`lateinit` local a prior jump left
  unassigned reports `K21001`, and an assignment to a `val` it assigned
  reports `K21002` (`SPC-1720`), while Java dead code keeps the vacuous
  state. When control enters a Kotlin `try` and no path completes into
  its `finally`, `CfgBuilder::cut_uncompleted_finallys` ends the normal
  copy of the `finally` without a successor, so the code after the `try`
  starts from the vacuous state: kotlinc runs one `finally` for every
  path, and none leaves it for that code. A live block meets no dead
  edge, so dead edges never change a live join. A dead edge is no
  control flow: `successors`, `predecessors`, the reachable set of
  `Cfg::traversal`, `reachable_blocks`, liveness, dominance and SSA
  ignore it, so `K20003` and `K29001`–`K29004` read the control-flow
  edges alone. The traversal's order does follow it, so in reverse
  postorder a jump comes before the dead code after it. A backward
  analysis starts the exit block and every block with no successors from
  `initial_state`. `AnalysisResults::traversal` keeps the order and the
  reachable set for consumers. The solver maintains one entry and one
  exit lattice state per basic block (bounded to `2 * |blocks|`) and
  merging incoming edges via `Analysis::merge` at join points rather
  than path-splitting (`REQ-7171`), with total `BitSet` operations
  (`REQ-2726`) and a 10,000-round cap returning a best-effort snapshot
  (`REQ-2724`). A state's clone, the empty set and the full set cost one
  node of the `BitSet` tree, and a merge, transfer or comparison costs
  the tree's paths where the states differ, so a visit never costs the
  number of tracked locals (`REQ-8530`). Each `solve` adds its block
  visits, every round included, to `flow_block_visits`, and the nodes
  its set operations built, combined or compared to `flow_state_words`
  (`SPC-0830`). Non-lattice analyses (`SsaForm` in `ssa.rs` and smart
  casts in `vlie-inference-bodies::InferenceFlow`) build on top of or
  outside `dataflow::solve`.
- **Definite assignment and unassignment (`definite_assignment.rs`)**:
- `DefiniteAssignment` is a forward intersection analysis with
  parameters, including typed Kotlin context parameters, assigned at
  entry (`REQ-2735`), `CfgOp::Vacuous` setting all bits (JLS 16.1.1),
  `CfgOp::Declare` and `CfgOp::Unassign` clearing the binding bit, and
  `CfgOp::Write` setting it.
- A companion forward possibly-assigned analysis (`PossiblyAssigned`)
  tracks JLS 16 definite unassignment (`final_write_violations`,
  `not_effectively_final`). On `CfgOp::Vacuous` (an untaken constant
  branch per JLS 16.1.1, the code after a switch expression without a
  result, or the path out of the last group of one that misses a value),
  `PossiblyAssigned` clears all bits, making every variable both
  definitely unassigned and definitely assigned so a blank `final` can
  be assigned on both branches of `if (true)`. `final_write_violations`
  tells `MightAlreadyBeAssigned` from `AssignedInLoop` by a first pass
  that unions forward edges only, a back edge being one whose target
  comes no later than its source in reverse postorder. The first pass
  follows dead edges as the solver does. The traversal orders blocks
  along them, a dead edge running from a jump to the code after it and
  so never being a back edge, and one walk of the reverse postorder
  settles every state.
- `definite_assignment_with_lambdas` uses a heap worklist to visit each
  `NestedGraph`, seeded with the definite-assignment state at its
  enclosing `CfgOp::Nested(i)` (JLS 16.1.10, `REQ-9732`). It records the
  nested graph's reads at that operation's position in the enclosing
  graph's reverse-postorder scan. Each lambda has its own graph, so its
  writes of a stored lambda do not flow back into the enclosing body. A
  Kotlin lambda with an invocation edge at `InvokeLambda`
  (`NestedGraph::invoked_in_place`) contributes what it definitely
  assigns where it completes normally. The typed bypass and back edges
  distinguish the invocation bounds, so an optional invocation also has
  a path with no new assignments. The possible-assignment analysis
  computes bottom-up `CallbackSummaries` of assignments on normal and
  abrupt exits of invoked subgraphs from the leaves upwards so nested
  lambdas stay linear in nesting depth. It unions assignments on
  completing paths into the normal continuation, and assignments that
  can occur during the invocation into exception handlers. Each invoked
  reassignment checks use the possible-assignment state at its caller's
  invocation operation; a stored lambda begins a separate
  local-declaration region. A jump out of the lambda, which is a `break`
  or `continue` of an enclosing loop, a `return@label` out of an
  enclosing lambda or a `return` from the function around them, is in
  `Cfg::nonlocal_exits` of its graph. Each graph around it passes the
  jump on until the one it leaves, which takes the state at the jump
  through `CfgOp::NestedExit`. When such a lambda has no normal
  completion, its call has none either: the path ends there as at a call
  of type `Nothing`. The dead code after it retains possible assignments
  made during the invocation but gains no new definite assignment. So
  `once { once { return 1 } }` ends a function that has to return.
  `Cfg::normal_exits` leaves the jumps out, and is what every analysis
  reads as the body's normal completion (`Cfg::completes_normally`). The
  structural plan uses `BodyWithSourceMap::returned_scope` to resolve
  which function or lambda a `return` leaves. Diagnostic materialization
  reads the resulting `FlowTransfer` destination and inference uses the
  same return-scope relation.
- Effective-finality analysis iterates the nested graphs, treating
  enclosing locals as possibly assigned on lambda entry. Its declaration
  worklist includes parameters and declarations of the entire lambda
  subtree. A lambda write to a binding outside that set marks the
  binding non-effectively final.
- Definite assignment checks every read, reachable or not, and
  `definitely_assigned_before` answers only for reachable blocks; normal
  completion (`unassigned_at_normal_completion`) reads only the
  reachable predecessors of `exit`.
- **Reachability (`reachability.rs`)**: Iterative DFS (`Vec::pop`) from
  `cfg.entry`; `unreachable_code` flags an expression only when its
  primary block and all `expr_copy_blocks` copies are unreachable.
  `never_run_exprs` enters no `Vacuous` block either, so it also has the
  code that a constant operand of a condition keeps from running, which
  JLS 14.22 takes as reachable, and the bodies of the lambdas there.
- **Liveness (`liveness.rs`)** — `liveness(cfg, candidate)` solves a
  backward union analysis over the body and each nested lambda graph. A
  read makes the binding live. A declaration or an `Unassign` ends its
  live range when walking backward, even on a loop back edge, but only a
  `Declare` declares a candidate. A write kills the preceding value
  unless the block's exception handler reads it: `Analysis::transfer`
  receives the handler's entry state for a backward analysis (`None`
  going forward), so a write in a `try` kills every value the handler
  doesn't read. The analysis summarizes reachable reads from the
  innermost lambdas outward, removing each lambda’s own parameters and
  declarations. At `CfgOp::Nested(i)` the enclosing graph adds the
  corresponding captured reads to its live set.
- **Liveness findings** — `UnreadLocal` lists reachable declarations
  without a read and their reachable non-initializer assignments.
  `DeadStore` identifies an unobserved write by both binding and
  expression, distinguishing the two stores in `int y = x = 1` while
  combining all reachable copies of a `finally` write. A read in dead
  code counts as a use. A dead read or a capture prevents dead-store
  findings on that binding. Only reachable declarations and writes in
  reachable graphs produce findings. For a clean body with an enabled
  liveness check, `flow_diagnostics` maps these results to `J50002` and
  `J50003` (`SPC-1850`) or `K29001`–`K29004` (`SPC-1929`).
- **Library-only analyses**: `Dominators` (Cooper-Harvey-Kennedy over
  RPO, 10,000-round cap) + `DominanceFrontiers` (Cytron), and `SsaForm`
  (iterated dominance frontier phi placement and explicit-stack
  non-recursive renaming, `REQ-2725`). None of these are called by
  `flow_diagnostics`. Every traversal over the CFG or dominator tree
  uses an explicit heap stack (`Enter`/`Exit` pattern matching `Cfg::po`
  and `RenameState::rename`, avoiding native stack overflow on deep
  dominator trees and verified on a 20,000-statement chain in
  `tests/crates/vlie-cfg-tests/tests/it/cfg.rs::ssa_rename_does_not_overflow_on_a_deep_dominator_tree`).

### Java flow diagnostics

Java flow reads `InferenceResult::java_exhaustive_switches`,
`vlie_resolve::constant::body_constants_with` (using `SwitchFacts` over
those switches so pattern variables introduced after enhanced switch
statements shadow constant fields), and
`vlie_resolve::completion::scopes_in_force` (parameterized by the same
switch set so pattern introductions after enhanced switch statements
match inference and name resolution), reporting all findings in a body
(`REQ-7555`). Blank `final` field initialization (`field_init.rs`) maps
switches in each synthetic initialization body back to their original
inferred bodies by `CstPtr` and feeds the resulting exhaustive switch
set into `constants_of_body_with`, `scopes_in_force`, and `cfg`, which
also gets the switch expressions whose groups miss a value, mapped back
the same way. Java flow reads `vlie_resolve::completion::body_walks`.
The completion reader shares the structural HIR graph for the body and
each statement root (a lambda body or a switch-expression arm) and
computes the JLS 14.22 completion, unreachable-statement and switch-arm
judgments from its control regions.

**Java reachability and assignment policies**: `J20001`, `J20002`,
`J20003`, `J19007`, `J22009`, `J20008`, and `J20006` arm completion
(`BodyWalks::of_root`) read `vlie_resolve::completion`, whereas `J20007`
(`cfg.switch_no_result`), `J20006` arm collection
(`cfg.switch_arm_blocks`), and definite assignment read
`vlie-cfg-queries`'s graph (definite assignment remains on the CFG
because it needs per-path assignment state).

**Past a switch expression**: a Java switch expression ends no path, so
the code after one that is reached is reachable in both judgments, also
when it has no case (`J22016`) or every arm throws or never ends
(`J20007`), as javac's `Flow.AliveAnalyzer` takes it. Where no arm and
no `yield` reaches the join of such a switch, the builder adds an edge
from the selector to it with a `CfgOp::Vacuous` block
(`continue_past_switch_expressions`). Every local is thus definitely
assigned and definitely unassigned there, as javac's
`Flow.AssignAnalyzer` takes it, and the end of the body after it can
still be `J20003`.

The last arm of a switch expression can also end without a value
(`J20006`). The state at the end of a rule's block reaches the join, and
so does the one at the end of the last colon-form group when the switch
is exhaustive. When the groups miss a value of the selector,
`Flow.AssignAnalyzer` takes the path out of the last one as dead, so
that path reaches the join through a `CfgOp::Vacuous` block: a local
keeps the state each `yield` gives it, and the code after the switch
stays reachable. `SwitchCoverage::uncovered_groups` names these
switches, those for which the pattern-set coverage of `J22001` finds a
missing value. A selector or label that doesn't resolve leaves the
coverage unknown, and the state at the end of the group is then kept.

**Initializer liveness**: `completion::body_ends_alive` answers javac's
`alive != DEAD`, which revives past a reported unreachable statement,
and `BodyReachability::abrupt_finallies` answers the same for each
`finally`. Past that statement, a value an arm gives makes the code
after its switch expression reached again, as javac's
`visitSwitchExpression` resolves a `yield` as alive, which decides
`J20003`. One graph-region judgment per root computes 14.22 completion.
Where it meets a `finally` that cannot complete, a second judgment
handles javac’s recovery liveness for all of them, so nested `finally`
blocks cost linear work. `initializers.rs` carries liveness from each
initializer of a class to the next: static field declarations and
`static` blocks in source order, then instance ones. The initializer
after a dead one is `J20001` and is taken as reachable. A block that
lowers to a body with `Expr::Missing`, a parse recovery, is taken to
complete. `stage_disagreement` in
`tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs` runs
with the Java and Kotlin diagnostics trials on the same attributed
database, before fixture edits. It checks that every structural edge
survives the typed stage or is marked dead and that new edges are
permitted by typed invocation bounds and exceptional exits. It also
checks the materialized CFG: required lambda completion, reachable
dead-value operations, and exhaustive match dispatch. The Java JLS
completion projection is checked against the same diagnostic graph,
excluding `catch` bodies, loop tests and updates, bodies with parse
errors, and files with misplaced jumps. Findings are sorted and reported
with the fixture's other failures. The typed structural checks also run
for recovered bodies; recovery can prevent a meaningful final-stage
comparison.

**Unconditional (even when the body contains `Expr::Missing`,
`REQ-2722`)**:

| Code                                              | Condition                                                                                                                                                                                                                                                                                                                                                             | Source                                    |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| `J21001 VariableMightNotBeInitialized`            | Local or blank `final` field read not definitely assigned on all paths, including inside lambdas (`definite_assignment_with_lambdas`) and `field_init`.                                                                                                                                                                                                               | `definite_assignment.rs`, `field_init.rs` |
| `J21002` / `J21003` / `J21005` / `J21006`         | Single-assignment violations on `final` locals, parameters, Lombok `val` (`infer.is_final_binding`), or blank `final` fields (`FinalViolation::{MightAlreadyBeAssigned, AssignedInLoop, Param, Initialized}`).                                                                                                                                                        | `definite_assignment.rs`, `field_init.rs` |
| `J21007 NonEffectivelyFinalCapture`               | Capture of a non-effectively-final enclosing local in a lambda body, local/anonymous class body (`collect_inner_class_captures`, `REQ-9732`), or switch guard.                                                                                                                                                                                                        | `flow_diagnostics.rs`                     |
| `FinalFieldNotInitializedInDefaultConstructor`    | Blank `final` field left unassigned by an implicit default constructor.                                                                                                                                                                                                                                                                                               | `field_init.rs`                           |
| `TryResourceNotEffectivelyFinal`                  | Try-with-resources expression resource that is not final or effectively final (`collect_resource_variables`), plus unreferenced-resource lint (`collect_unreferenced_resources`).                                                                                                                                                                                     | `flow_diagnostics.rs`                     |
| `J19007`, `J22009 FallthroughToPattern`, `J20008` | Switch group / `finally` normal-completion checks (`collect_completion_diagnostics` via `vlie_resolve::completion`). Runs unconditionally without the `clean_parse` gate and walks unreachable code (`walk_dead_code = true`) so fall-throughs inside unreachable switch statements and after parse errors report, matching javac's `Flow.AliveAnalyzer.visitSwitch`. | `flow_diagnostics.rs`                     |

- **Java capture traversal**. A heap task stack visits HIR expressions
  in capture-check order and brackets lambda bodies and switch guards
  with frame entry and exit. It visits a switch's scrutinee, then each
  arm's pattern expressions, guard, and body. A separate operand
  worklist finds type-test bindings local to the guard. A
  non-effectively-final read reports at its source range when the
  binding has no prior capture report. Each forbidden captured
  assignment reports at its target (`REQ-2902`, `REQ-9889`).

**Clean-parse gated (suppressed when any `Expr::Missing` exists in the
body, `REQ-2723`)**:

| Code                                              | Condition                                                                                                                                                                                                                                    | Source                            |
| ------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------- |
| `J50002 UnusedLocalVariable` / `J50003 DeadStore` | Off by default. A candidate local nothing reads, and a write no read sees (`liveness`, `REQ-8583`).                                                                                                                                          | `unused_locals.rs`, `liveness.rs` |
| `J20001 UnreachableStatement`                     | Each statement javac reports as unreachable in a body or lambda (`BodyReachability::reported_unreachable`): the first after a dead end, whose report makes the statements after it reachable again (`vlie_resolve::completion::body_walks`). | `flow_diagnostics.rs`             |
| `J20002 InitializerCannotCompleteNormally`        | Initializer block after which javac's liveness is dead (`completion::body_ends_alive`), judged class by class in javac's initializer order.                                                                                                  | `initializers.rs`                 |
| `J20003 MissingReturnStatement`                   | Value-returning method whose body's end javac finds alive (`reach.reaches_end`), also after an unreachable statement it reported, reported at the closing brace.                                                                             | `flow_diagnostics.rs`             |
| `J20006 SwitchExpressionCompletesNormally`        | Switch-expression arm block that can complete normally without yielding (`cfg.switch_arm_blocks` checked with the arm's walk, `BodyWalks::of_root`).                                                                                         | `flow_diagnostics.rs`             |
| `J20007 SwitchExpressionNoResultExpressions`      | Switch expression with no result expression, whether or not an arm completes normally (`cfg.switch_no_result`).                                                                                                                              | `flow_diagnostics.rs`             |
| `J22001` / `J22002`                               | Non-exhaustive switch expression or enhanced switch statement over a resolved selector, using the pattern-set coverage computation (`collect_exhaustiveness`, SPC-1400).                                                                     | `exhaustiveness.rs`               |
| `J32003` / `J32004`                               | Explicit `close()` on a try-with-resources variable and unreferenced try-with-resources variables (`try_resources.rs`, `SPC-1832`).                                                                                                          | `try_resources.rs`                |

### Kotlin flow diagnostics

Kotlin flow builds the CFG with empty `BodyConstants` (folding bare
boolean literals). `KotlinInputs::gather` reads missing `when` cases and
local callable value bindings from inference for diagnostics and
`FlowBody`. `kotlin_body_cfg` supplies the typed edge view and the
Kotlin operation semantics. The typed edges carry guaranteed invocation,
normal completion and repeats, and the view exposes non-local loop-jump
facts. The structural lambda-to-call relation identifies direct
callbacks. Their nested graphs are registered when the literals are
created. In-place callback execution and non-local exits are
materialized after all call arguments have evaluated, in `call_lambdas`
order. Optional invocation edges bypass the nested graph. A typed back
edge permits repeated execution of the nested graph after its normal
return. `kotlin_when_coverage` and `in_progress_when_coverage` in
`vlie-inference-branch-coverage/src/flow_match.rs` answer, for each
`when` with a subject and no unguarded `else`, whether it is exhaustive,
has a value without a branch, or is unknown: a type involved didn't
resolve or a hierarchy can't be read whole. Modeled Kotlin builtins
count as known types (`type_is_known_for_comparison`) even when no
standard library is on the classpath. Coverage compares unguarded
conditions, and what inference ruled out for the subject
(`InferenceResult::ruled_out`), with each resolved subject component,
expanding intersection types, captured upper bounds, and declared
type-parameter bounds (or Kotlin's implicit `kotlin.Any?` bound when a
type parameter declares none) with a cycle guard. Flexible subjects use
their lower bound, and unknown platform nullability needs no null case.
Coverage checks each component's own nullability. A type parameter's
bounds retain their declared nullability, independently of the
parameter's nullable marker or its other bounds. A non-null
intersection, including `T & Any`, makes its components non-null using
the shared null-exclusion proof. A nullable component requires a null
case or a positive nullable type test. An unguarded self-type or
supertype test covers a resolved non-null component, and equality with a
singleton object or bare companion-object reference covers its own type.
`Nothing` has no non-null values to cover. Boolean values, enum entries
and non-sealed descendants form finite coverage domains. `Origin` tells
which of them a statement has to cover. The subject's own class counts
for every compiler, and an intersection that comes down to one class,
since its other parts are supertypes of it, is that class. The parts of
another intersection count, as the bound of a captured type does, for a
compiler from 2.1.20 on, and a type parameter's bounds for such a
compiler from language version 2.1 on (SPC-0180). The recorded type of a
subject whose value has a captured type is its bound, and
`InferenceResult::is_captured_subject` says so (SPC-0560). A subject
that the `when` declares has the type of its declaration. A value of the
type `Nothing?` in a condition covers `null`. Sealed intermediates
expand through the Kotlin source named subtype index, Kotlin binary
sealed-subclass metadata, or Java resolved permits. Kotlin reads Java
permits independently of the reader's Java release. A concrete Java
sealed class contributes its own case alongside its subclasses,
including when it is a sealed intermediate. A complete sealed
intermediate with no subclasses contributes no cases. Incomplete permit
lists do not establish a closed hierarchy. No condition covers an
`expect` type, as for kotlinc, except `kotlin.Boolean` whose two truth
values remain closed; an `expect` sealed or enum type still counts as
finite. Coverage reads canonical singleton, companion-object and enum
references and positive and negated type tests (mapping function-type
conditions to `FunctionN` or `SuspendFunctionN` and unwrapping flexible
lower bounds), including alternatives. A negated type test covers a
sealed leaf when neither nominal type is a subtype of the other. Guarded
conditions supply no coverage. Subjectless `when` retains its existing
`else` handling. A value condition that names no case covers none. Flow
diagnostics report `K22006` for a missing case (`SPC-1730`); the last
expression of a lambda literal gives no value, while the body of a local
or anonymous function (`BodySourceMap::local_funs`) does. Proven
exhaustive matches complete normally only through their arms. The
failure of a trailing guard leads to an unreachable block with no path
to the function exit. Kotlin guards retain conditional reachability for
literal tests, like source `if` conditions (`REQ-6601`, `REQ-6551`,
`REQ-6593`).

The Kotlin CFG resolves bare paths through the scope index and skips
local function declarations identified by the source map. A property
read or write beside a same-named function therefore does not emit a
flow operation on that function's binding (SPC-0540).

The CFG runs the following passes:

- **Jump traversal**. A LIFO worklist visits body roots and ordinary HIR
  children from `vlie_hir_queries::each_child` in order, without native
  call recursion (`REQ-2902`, `REQ-9889`). Tasks bracket loop bodies and
  steps, call-argument lambda bodies, and standalone lambda or
  local-function defaults and bodies with their frames. The walker
  visits each call receiver and argument in HIR order and determines a
  lambda argument’s frame from its call and argument index. A break or
  return value is visited before its jump check.
- **Non-local jumps and returns (`Walker`)**: Tracks enclosing
  `Frame::{Loop, Lambda { transparent }, LocalFunction}`. Reports
  `K19010` (`KNonLocalBreakInNonInlineLambda`), `K19011`
  (`KNonLocalContinueInNonInlineLambda`), and `K27013`
  (`KBreakContinueInInlineLambdaBelowMinVersion`) when
  `break`/`continue` crosses a lambda boundary (`REQ-8452`, `REQ-8453`),
  `K20002` (`KReturnInFunctionWithExpressionBody`) for non-local returns
  into expression-bodied functions, and `K19009` (`KReturnNotAllowed`)
  for unlabeled `return` inside a non-inline lambda (`check_return`) and
  for disallowed invocations or forwarding of an enclosing `inline`
  function's or `inline` property setter's inlinable non-`crossinline`
  functional parameter (`check_call`, collecting enclosing parameters
  across object-literal and local-class boundaries via
  `FunctionLoc::parent` and `is_kotlin_function_type`), both gated on a
  clean body with no `Expr::Missing` (`REQ-2723`). `check_jump` stops at
  `Frame::LocalFunction` (including `KT_ANONYMOUS_FUN_EXPR`,
  `fun { ... }`, which is a hard boundary and never inline-transparent
  for `break`/`continue`), leaving jumps across a function or a class to
  the structural `LoopJumpTarget`. `Walker` uses the shared
  `vlie-inference-bodies::inline_argument_kind` policy (reading callee
  declarations in the caller's compilation view via
  `vlie_def::type_decl_from`, recognizing 2-parameter Kotlin array
  constructors via `InlineCallee::Constructor`, and verifying resolved
  non-nullable functional parameter types) and treats unresolved callees
  as non-transparent (`false`). Inference records reachable non-local
  loop jumps keyed by each crossed lambda. The CFG propagates abrupt
  edges through the enclosing callback graphs to the identified loop
  targets alongside normal callback completion. Each edge passes through
  enclosing `finally` blocks and carries the definite-assignment state
  at its abrupt completion.
- **Placement and language gating**: The walker lives in
  `vlie-cfg-queries::kotlin_jumps` as a Kotlin-only built-in rather than
  in `vlie-parse-queries` syntax analysis (validity depends on the
  resolved callee's `inline` modifier and the parameter's
  `noinline`/`crossinline` modifiers, which CST-only analysis cannot
  see; CST keeps `KT_LAMBDA_EXPR` transparent for the loop a jump binds
  to and delegates lambda-boundary transparency to `flow_diagnostics`),
  `vlie-inference-bodies` (avoids conflating call typing with
  control-flow frame tracking), or a separate crate (one flow-only check
  does not justify a dedicated crate). The walker runs on Kotlin bodies
  only (`REQ-2721`) because Java has no `inline` lambda construct, so
  Java's structural jump-context checks (`J19001`–`J19005`) already
  treat Java lambda bodies as opaque jump boundaries; running
  `check_jump` on Java would double-report invalid jumps out of Java
  lambdas (verified by
  `tests/diagnostics/java/19-control-flow-jumps/BreakOutsideSwitchOrLoop_004.java`).
- **Unconditional CFG checks**:
- `K21001 KUninitializedVariable` (`definite_assignment_with_lambdas`,
  parameter-default checks, constructor-delegation checks, and captured
  reads). A property read reported under the implicit-type cycle rule
  (`K10001`, `SPC-1610`) is excluded from this check. A forward read of
  a property whose initializer computes its own type still requires
  assignment. Reads of `lateinit` locals (`Body::lateinit_locals`) are
  exempt from this diagnostic, including declarations with an invalid
  modifier. The assignment facts continue to describe actual writes.
- `K21002 KValReassignment` (`definite_assignment::kotlin_reassignments`
  and `captured_reassignments` for `!is_mutable` bindings).
- `K11010 KTailRecursionInTry` (`tailrec` function calling itself inside
  a block with `block.exception.is_some`, cross-referenced with
  `infer.is_self_recursive_call`, deduplicated across `finally` copies).
- **Clean-parse gated CFG checks**:
- `K20003 KUnreachableCode`: Warning (configurable via `check_enabled`,
  `REQ-7556`; off by default, as kotlinc reports it only under
  `-Wextra`) reported at the earliest unreachable expression from
  `unreachable_code(&cfg)`.
- `K20001 KNoReturnInFunctionWithBlockBody`: Block-body function or
  getter with a return type that doesn't expand to `Unit` or `Nothing`
  through its typealiases (`vlie_def::expand_kotlin_type`) where
  `Cfg::reaches_body_end` finds a reachable normal fall-through edge to
  the exit (`SPC-1710`), reported at the closing brace.
- `K29001`–`K29004`: Off by default, as kotlinc reports them only under
  `-Wextra`. Unused, never-read and overwritten locals from `liveness`
  (`REQ-8583`, `SPC-1929`).

Every liveness code is configurable per code: `[lint.rules]` turns it on
with a level, re-levels it or turns it off, as it does `K20003`
(`REQ-8587`).

### Performance targets

| Operation           | Target                |
| ------------------- | --------------------- |
| CFG construction    | < 1 ms (`REQ-2727`)   |
| Definite assignment | < 0.5 ms (`REQ-2728`) |
| Liveness            | < 0.5 ms (`REQ-2729`) |
| Reachability        | < 0.1 ms (`REQ-2730`) |

The targets are SHOULD budgets for one pass over one function body,
measured locally and gated by no CI check. `cargo xtask bench flow`
measures them (`SPC-0830`). It loads each project of the eight-project
multilingual probe set in process, prepares the flow inputs of every
body flow analysis checks untimed through `FlowBody::prepare` (a
declaration with no body is skipped), on a thread with the analysis
stack, and times four passes over each body: `FlowBody::graph` (the Java
`cfg` builder or the Kotlin builder), `definite_assignment` (with lambda
bodies for Java), `liveness` over every local, and `unreachable_code`.
Those four run over every local and graph, where the diagnostics query
reads Java's unreachable statements from
`vlie_resolve::completion::body_walks` and runs liveness only for the
locals its codes report. It reports each pass's median, 95th percentile,
99th percentile and slowest body beside the budget, with the body count.
Every figure is the minimum over `--runs` timed passes, reported with
its spread. A statement that a budget is met cites such a run on a
`--profile dist` build.

Measured with `cargo xtask bench flow --runs 5` on a `--profile dist`
build, on Linux aarch64 with 6 cores and a warm stub cache. Each cell is
the minimum of five runs, in microseconds per body (p50 / p95 / p99 /
max). Disruptor and vavr were loaded without a project model, and pmd's
model was invalid so its source roots came from convention detection;
hikaricp and jackson-databind loaded with theirs.

| Project (bodies)          | CFG (< 1,000)          | Definite assignment (< 500) | Liveness (< 500)       | Reachability (< 100)   |
| ------------------------- | ---------------------- | --------------------------- | ---------------------- | ---------------------- |
| disruptor (2,371)         | 1.0 / 5.8 / 10.4 / 30  | 0.5 / 3.0 / 6.2 / 20        | 0.5 / 4.8 / 9.3 / 30   | 0.1 / 0.5 / 1.0 / 2.0  |
| hikaricp (1,616)          | 0.8 / 10.3 / 18.0 / 47 | 0.5 / 8.3 / 17.4 / 37       | 0.5 / 9.7 / 18.7 / 59  | 0.1 / 1.1 / 2.0 / 3.5  |
| vavr (12,485)             | 1.5 / 5.8 / 10.8 / 166 | 0.5 / 2.6 / 5.2 / 58        | 0.8 / 3.9 / 7.8 / 101  | 0.1 / 0.3 / 0.7 / 3.7  |
| jackson-databind (29,416) | 1.0 / 6.3 / 13.1 / 49  | 0.4 / 2.7 / 9.5 / 45        | 0.5 / 4.2 / 12.5 / 64  | 0.1 / 0.5 / 1.3 / 9.3  |
| pmd (25,816)              | 1.0 / 6.5 / 13.4 / 101 | 0.4 / 4.0 / 12.2 / 242      | 0.5 / 5.3 / 12.4 / 297 | 0.1 / 0.6 / 1.4 / 32.6 |

Every pass meets its budget at every percentile for the five projects in
the table; their slowest body takes 297 µs in liveness (pmd), against
500 µs. The table contains no measurements for `hamkrest`, `ktlint`, or
`retrofit`.

The median is a fraction of a microsecond, near the timer's resolution,
so the spread of the run-to-run minimum is large for the low percentiles
(a few percent to several thousand percent) and small for the slowest
bodies of the larger projects (9% to 56% for pmd and vavr).

## Failure paths

- **Malformed bodies and `clean_parse` split (`REQ-2722`, `REQ-2723`)**:
  `CfgBuilder::lower_expr` lowers `Expr::Missing` as an inert
  `CfgOp::Expr` leaf that neither adds branches nor drops successor
  edges, and a malformed `Stmt::Let` initializer emits `CfgOp::Write`,
  keeping binding read/write bits and block topology in sync. Because
  parser error recovery folds trailing error tokens into block structure
  — potentially losing reads and compromising path reachability,
  completion, exhaustiveness and liveness — `Analysis::State` stays a
  plain `BitSet` rather than a three-state
  (`Known`/`Unknown`/`Inconsistent`) poison lattice that would require
  rewriting every analysis's merge and transfer functions. `clean_parse`
  is scoped per function body (not per file or sub-block region), and
  every flow diagnostic is classified once before wiring into either the
  unconditional per-binding/structural group (`REQ-2722`) or the
  `clean_parse`-gated path/completion/exhaustiveness/liveness group
  (`REQ-2723`). Pinned by
  `definite_assignment_survives_an_unrelated_missing_expr_in_the_same_body`
  and
  `unreachable_code_stays_suppressed_by_a_missing_expr_in_the_same_body`
  in `tests/crates/vlie-cfg-tests/tests/it/cfg.rs`. Any `Expr::Missing`
  suppresses all `clean_parse`-gated diagnostics across the whole body
  regardless of distance from the error.
- **Malformed catch clauses (`REQ-8589`)**: A catch clause with no
  exception type lowers with an empty `exception_types` slice and
  receives exception edges.
- **Fixpoint cap (`REQ-2724`)**: Both `dataflow::solve` (`dataflow.rs`)
  and `Dominators::compute` (`dominators.rs`) cap iteration at
  `MAX_ITERATIONS = 10_000` rounds (matching the `MAX_SUPERTYPE_NODES`
  backstop convention, chosen far above real-world `O(h * b)`
  convergence) and silently return their last, potentially unconverged
  snapshot without logging or aborting, degrading a pathological body to
  imprecise flow diagnostics rather than hanging. The `dataflow::tests`
  unit test drives `solve` with a non-monotone counting analysis and
  asserts that it returns the state of the last permitted round.
- **Panic isolation by construction (no `catch_unwind`)**:
  `vlie-cfg-queries` forbids `catch_unwind` everywhere and forbids
  `.unwrap` outside tests; per-stage and per-unit panic containment
  belong to the multi-file analysis driver
  (`vlie-analysis::driver::unit::catch_unit`, `SPC-0130`, `REQ-8591`).
  Isolation inside `vlie-cfg-queries` holds by construction through
  per-function `flow_diagnostics` queries (`REQ-2734`), total `BitSet`
  dataflow operations (`REQ-2726`), iterative explicit-stack traversals
  (`Cfg::po`, `ssa::rename`, `REQ-2725`), and the 10,000-round fixpoint
  caps (`REQ-2724`). Every dataflow operation is written total by hand.
