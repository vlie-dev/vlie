// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CFG data model: basic blocks, operations, terminators, and the graph itself.
//!
//! The CFG is built from a typed HIR [`Body`](vlie_hir::Body) by
//! [`cfg()`](crate::builder::cfg). Blocks live in an
//! [`Arena`](la_arena::Arena); edges are implicit in each block's
//! [`Terminator`] and exception handler. A Kotlin graph also has dead edges,
//! [`BasicBlock::dead_successor`], which carry assignment facts past a jump
//! and are no control flow. There is no `petgraph` dependency — traversal
//! helpers ([`Cfg::rpo`], [`Cfg::po`]) operate directly on the arena.

use std::sync::Arc;

use la_arena::{Arena, ArenaMap};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use vlie_hir::{BindingId, ExprId, PatId};

/// Identity of a basic block within a [`Cfg`].
pub type BasicBlockId<'db> = la_arena::Idx<BasicBlock<'db>>;

/// What inference decides about the switches of a Java body for its graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwitchCoverage<'db> {
    /// The switches that must be exhaustive, and so complete normally only
    /// through their arms (JLS 14.11.1.1, 14.22): every switch expression, and
    /// each enhanced switch statement (JLS 14.11.2). It doesn't tell whether
    /// one is exhaustive.
    pub expected_exhaustive: FxHashSet<ExprId<'db>>,
    /// The switch expressions of colon-form groups known to leave a value of
    /// their selector without a case. Running out of the last group leaves
    /// nothing assigned to the code after such a switch: javac's
    /// `Flow.AssignAnalyzer` takes that path as dead.
    pub uncovered_groups: FxHashSet<ExprId<'db>>,
}

/// A control-flow graph for a single function/method body.
///
/// Blocks are stored in an arena; predecessors are precomputed for efficient
/// backward dataflow. `locals` maps each tracked [`BindingId`] to a dense
/// index for bit-vector dataflow states, the same for a body's graph and the
/// graphs of its lambdas.
#[derive(Debug, Clone, PartialEq)]
pub struct Cfg<'db> {
    /// All basic blocks. `entry` and `exit` are always present.
    pub blocks: Arena<BasicBlock<'db>>,
    /// The unique entry block (no predecessors).
    pub entry: BasicBlockId<'db>,
    /// The unique exit block (no successors). All normal returns and the
    /// fall-through tail flow here.
    pub exit: BasicBlockId<'db>,
    /// Precomputed predecessor lists, one entry per block.
    pub predecessors: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>>,
    /// The dead predecessors of each block a dead edge ends at, the blocks
    /// whose [`BasicBlock::dead_successor`] it is, in arena order. A block
    /// with no dead predecessor has no entry.
    pub dead_predecessors: FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>>,
    /// Maps each lowered [`ExprId`] to the block it was lowered into. Used by
    /// reachability to attribute unreachable expressions to source ranges.
    pub expr_block_map: FxHashMap<ExprId<'db>, BasicBlockId<'db>>,
    /// The further blocks an expression lowered more than once is placed in,
    /// a `finally` body having one copy per way control leaves its `try`.
    /// An expression is unreachable only when every copy is.
    pub expr_copy_blocks: FxHashMap<ExprId<'db>, SmallVec<[BasicBlockId<'db>; 1]>>,
    /// Dense list of locals (parameters and `let`/`var` bindings) tracked by
    /// dataflow, every binding of the body in arena order, so a binding's
    /// bit position is its arena index ([`Cfg::local_idx`]). The body's graph
    /// and its lambdas' graphs share the one list.
    pub locals: Arc<[BindingId<'db>]>,
    /// Bit indices (into `locals`) of the function's parameters, which are
    /// definitely assigned on entry.
    pub params: Box<[usize]>,
    /// Locals their declaration assigns: an initializer, a catch parameter or
    /// a pattern binding. Each [`CfgOp::Declare`] of one is followed in its
    /// block by the declaration's own [`CfgOp::Write`]. Whether a declaration
    /// assigns its local doesn't depend on where it is read from, so the body's
    /// graph and its lambdas' graphs share the one set of the whole body.
    pub declared_with_value: Arc<FxHashSet<BindingId<'db>>>,
    /// Block-bodied arms of a switch *expression* that control leaves the
    /// switch from, each with its switch expression: an arm whose body can
    /// complete normally (JLS 14.22) fails to yield a value,
    /// `SwitchExpressionCompletesNormally`. A rule's arm is its block; a
    /// colon-form group's arm is a block with no source of its own, because
    /// it runs the groups it falls into after its own.
    pub switch_arm_blocks: Box<[(ExprId<'db>, ExprId<'db>)]>,
    /// Switch-*expression* nodes with no `yield` and no expression arm:
    /// `SwitchExpressionNoResultExpressions`.
    pub switch_no_result: Box<[ExprId<'db>]>,
    /// The graphs of the lambda bodies this body contains, each reached by a
    /// [`CfgOp::Nested`] at the point the lambda appears. Stored lambdas run
    /// later and start from the state where they appear (JLS 16.1.10); Kotlin
    /// in-place callbacks (`invoked_in_place` / `called_in_place`) also flow
    /// assignments back into the enclosing graph and may leave via
    /// [`CfgOp::NestedExit`].
    pub nested: Box<[NestedGraph<'db>]>,
    /// Whether this is a lambda body's graph. No local declared outside a
    /// lambda is definitely unassigned before its body (JLS 16.1.10), so its
    /// graph starts with every local possibly assigned.
    pub lambda_body: bool,
    /// The blocks of a Kotlin lambda body's graph that end in a jump to a
    /// graph around it, each with the jump: a `break` or `continue` of an
    /// enclosing loop, or a `return` out of an enclosing lambda or of the
    /// function around them. No completion of the lambda itself.
    pub nonlocal_exits: Box<[(ExprId<'db>, BasicBlockId<'db>)]>,
}

/// The graph of a lambda body inside another graph. It shares the enclosing
/// graph's locals and their indices, both graphs being built over one HIR
/// body, and has the lambda's parameters as its `params`.
#[derive(Debug, Clone, PartialEq)]
pub struct NestedGraph<'db> {
    /// The lambda expression.
    pub lambda: ExprId<'db>,
    pub graph: Cfg<'db>,
    /// The typed graph invokes this lambda at the call site. Optional
    /// invocations have a bypass edge around the operation that invokes it.
    pub invoked_in_place: bool,
    /// Whether the call the lambda is passed to runs it at least once before
    /// it completes, by a Kotlin `callsInPlace` contract of `EXACTLY_ONCE` or
    /// `AT_LEAST_ONCE`: what its body definitely assigns where it completes
    /// normally, the enclosing graph has assigned past the lambda.
    pub called_in_place: bool,
}

/// A maximal straight-line sequence of operations ending in a [`Terminator`].
#[derive(Debug, Clone, PartialEq)]
pub struct BasicBlock<'db> {
    /// Operations executed in order. Reads/writes feed dataflow gen/kill sets
    /// without re-walking the HIR.
    pub ops: SmallVec<[CfgOp<'db>; 4]>,
    /// How control leaves this block.
    pub terminator: Terminator<'db>,
    /// The handler an exception raised in this block reaches: the innermost
    /// `catch` dispatch or `finally` of the `try` region the block lies in,
    /// or `None` outside every `try`. The edge carries the block's end state,
    /// and a `try`'s empty entry block carries the state before it, so a
    /// handler meets the state before the `try` with every state inside it
    /// (JLS 16.2.15).
    pub exception: Option<BasicBlockId<'db>>,
    /// In a Kotlin graph, the block of the code that follows the jump
    /// (`return`, `throw`, `break`, `continue`) that ends this block: the
    /// rest of the expression that holds the jump, then the next statement.
    /// Each jump has a dead block of its own, and where paths join, that
    /// block continues to the join. A loop's constant condition has a dead
    /// edge too, to the exit it never takes. The edge carries the block's end
    /// state into the dead code, as kotlinc's graph keeps it. It is no
    /// control flow:
    /// [`BasicBlock::successors`], reachability, liveness and dominance
    /// ignore it, and only an analysis that
    /// [follows dead edges](crate::Analysis::follows_dead_edges) reads it.
    /// A Java graph has none, its dead code starting from the vacuous state
    /// of JLS 16.
    pub dead_successor: Option<BasicBlockId<'db>>,
}

impl<'db> BasicBlock<'db> {
    fn new(exception: Option<BasicBlockId<'db>>) -> Self {
        Self {
            ops: SmallVec::new(),
            // Blocks start `Unreachable`; the builder rewrites the terminator
            // as it discovers how control leaves the block. Any block that
            // keeps `Unreachable` genuinely has no outgoing edge.
            terminator: Terminator::Unreachable,
            exception,
            dead_successor: None,
        }
    }

    /// The terminator's successors, then the exception handler, in a
    /// deterministic order and without repeats.
    pub fn successors(&self) -> SmallVec<[BasicBlockId<'db>; 4]> {
        let mut out = self.terminator.successors();
        if let Some(h) = self.exception
            && !out.contains(&h)
        {
            out.push(h);
        }
        out
    }
}

/// A single operation inside a [`BasicBlock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfgOp<'db> {
    /// A read of a local (`x` in expression position).
    Read(BindingId<'db>, ExprId<'db>),
    /// A write to a local (`x = …`, `let x = …`, `x++`).
    Write(BindingId<'db>, ExprId<'db>),
    /// A completed non-local store (`this.f = …`, `a[i] = …`, `this.f++`)
    /// emitted after both the target and right-hand side have completed.
    Store(ExprId<'db>),
    /// Any other side-effecting / value expression with no local read/write
    /// relevance (calls, literals, field access, …).
    Expr(ExprId<'db>),
    /// The block lies on an edge no run takes, though 14.22 keeps the code it
    /// leads to reachable: the one a constant condition can't take (JLS
    /// 16.1.1), the one past a switch expression whose arms all end abruptly,
    /// or the one out of the last group of a switch expression that isn't
    /// exhaustive. Every local is definitely assigned and definitely unassigned
    /// along it.
    Vacuous,
    /// A local's declaration is reached: from here the local is neither
    /// definitely assigned nor possibly assigned, so a local declared in a
    /// loop body starts unassigned on every iteration.
    Declare(BindingId<'db>),
    /// A local enters scope without its declaration running: a local a
    /// switch block declares is in scope in every later group, and starts
    /// unassigned on each entry to the switch (JLS 16.2.9). It resets the
    /// local's assignment state as [`CfgOp::Declare`] does, but declares
    /// nothing.
    Unassign(BindingId<'db>),
    /// A lambda appears here: the index of its graph in [`Cfg::nested`].
    Nested(u32),
    /// The jump of a nested lambda to this graph or one around it
    /// ([`Cfg::nonlocal_exits`]), carrying its own flow state to the
    /// enclosing graph instead of the normal completion.
    NestedExit(u32, ExprId<'db>),
}

/// How control leaves a [`BasicBlock`].
#[derive(Debug, Clone, PartialEq)]
pub enum Terminator<'db> {
    /// Unconditional jump.
    Goto(BasicBlockId<'db>),
    /// Two-way conditional branch on a boolean `condition`.
    Branch {
        condition: ExprId<'db>,
        then_block: BasicBlockId<'db>,
        else_block: BasicBlockId<'db>,
    },
    /// `switch` / `when` over `scrutinee`. Each arm carries the pattern it
    /// matched (when known) and its target block. `default` is the
    /// fall-through taken when no arm matches (absent when the match is
    /// syntactically exhaustive via a wildcard arm). A Java switch expression
    /// none of whose arms gives a value has the [vacuous](CfgOp::Vacuous)
    /// edge past it here.
    Switch {
        scrutinee: ExprId<'db>,
        arms: Box<[(Option<PatId<'db>>, BasicBlockId<'db>)]>,
        default: Option<BasicBlockId<'db>>,
    },
    /// Function return — edge to [`Cfg::exit`].
    Return { exit: BasicBlockId<'db> },
    /// `throw` — edge to the nearest enclosing handler, or [`Cfg::exit`].
    Throw { target: BasicBlockId<'db> },
    /// No successors. Either the genuine exit terminator or dead code after a
    /// diverging construct (`return`/`throw`/`break`/`continue`/infinite loop).
    Unreachable,
}

impl<'db> Terminator<'db> {
    /// The successor blocks of this terminator, in a deterministic order.
    pub fn successors(&self) -> SmallVec<[BasicBlockId<'db>; 4]> {
        let mut out = SmallVec::new();
        match self {
            Terminator::Goto(b)
            | Terminator::Return { exit: b }
            | Terminator::Throw { target: b } => {
                out.push(*b);
            }
            Terminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                out.push(*then_block);
                out.push(*else_block);
            }
            Terminator::Switch { arms, default, .. } => {
                for (_, b) in arms.iter() {
                    out.push(*b);
                }
                if let Some(d) = default {
                    out.push(*d);
                }
            }
            Terminator::Unreachable => {}
        }
        out
    }
}

impl<'db> Cfg<'db> {
    /// The bit index assigned to `binding`, if it is a tracked local.
    pub fn local_idx(&self, binding: BindingId<'db>) -> Option<usize> {
        let index = u32::from(binding.into_raw()) as usize;
        (self.locals.get(index) == Some(&binding)).then_some(index)
    }

    /// The blocks among `reachable` that the body completes normally from:
    /// one that falls off its end, or ends in a `return` that leaves the body
    /// itself. A jump out of a lambda, to a graph around it, completes none.
    pub fn normal_exits(&self, reachable: &FxHashSet<BasicBlockId<'db>>) -> Vec<BasicBlockId<'db>> {
        let nonlocal: FxHashSet<_> = self.nonlocal_exits.iter().map(|(_, block)| block).collect();
        self.predecessors(self.exit)
            .iter()
            .copied()
            .filter(|pred| {
                reachable.contains(pred)
                    && !nonlocal.contains(pred)
                    && match self.blocks[*pred].terminator {
                        Terminator::Goto(target) => target == self.exit,
                        Terminator::Return { .. } => true,
                        _ => false,
                    }
            })
            .collect()
    }

    /// Whether the body can complete normally ([`Cfg::normal_exits`]).
    pub fn completes_normally(&self) -> bool {
        let reachable = crate::reachable_blocks(self);
        self.normal_exits_iter(&reachable).next().is_some()
    }

    /// Whether a reachable path falls off the body, without an explicit
    /// return or a non-local jump.
    pub fn reaches_body_end(&self) -> bool {
        let reachable = crate::reachable_blocks(self);
        self.normal_exits_iter(&reachable).any(|block| {
            matches!(self.blocks[block].terminator, Terminator::Goto(target) if target == self.exit)
        })
    }

    fn normal_exits_iter<'a>(
        &'a self,
        reachable: &'a FxHashSet<BasicBlockId<'db>>,
    ) -> impl Iterator<Item = BasicBlockId<'db>> + 'a {
        let nonlocal: FxHashSet<_> = self
            .nonlocal_exits
            .iter()
            .map(|(_, block)| *block)
            .collect();
        self.predecessors(self.exit)
            .iter()
            .copied()
            .filter(move |pred| {
                reachable.contains(pred)
                    && !nonlocal.contains(pred)
                    && match self.blocks[*pred].terminator {
                        Terminator::Goto(target) => target == self.exit,
                        Terminator::Return { .. } => true,
                        _ => false,
                    }
            })
    }

    /// Number of tracked locals (bit-vector width for dataflow).
    pub fn num_locals(&self) -> usize {
        self.locals.len()
    }

    /// Predecessors of `block`.
    pub fn predecessors(&self, block: BasicBlockId<'db>) -> &[BasicBlockId<'db>] {
        self.predecessors
            .get(block)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// The dead predecessors of `block`: the blocks whose jump it follows,
    /// along a [dead edge](BasicBlock::dead_successor).
    pub fn dead_predecessors(&self, block: BasicBlockId<'db>) -> &[BasicBlockId<'db>] {
        self.dead_predecessors
            .get(&block)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Successors of `block`.
    pub fn successors(&self, block: BasicBlockId<'db>) -> SmallVec<[BasicBlockId<'db>; 4]> {
        self.blocks[block].successors()
    }

    /// Reverse postorder from the entry block — the natural iteration order for
    /// forward dataflow.
    pub fn rpo(&self) -> Vec<BasicBlockId<'db>> {
        let mut post = self.po();
        post.reverse();
        post
    }

    /// Postorder from the entry block — the natural iteration order for
    /// backward dataflow.
    pub fn po(&self) -> Vec<BasicBlockId<'db>> {
        let mut visited: FxHashSet<BasicBlockId<'db>> = FxHashSet::default();
        let mut order = Vec::with_capacity(self.blocks.len());
        self.postorder_from(self.entry, false, &mut visited, &mut order);
        order
    }

    /// Every block in postorder: from the entry, then from each block no
    /// other block reaches, in arena order, then from each block left over,
    /// which lies on a cycle no root reaches. The order follows dead edges,
    /// so in reverse postorder a jump comes before the dead code after it,
    /// and an edge runs against that order only if it's a back edge. What
    /// counts as reachable doesn't follow them.
    pub fn traversal(&self) -> Traversal<'db> {
        let mut visited: FxHashSet<BasicBlockId<'db>> = FxHashSet::default();
        let mut postorder = Vec::with_capacity(self.blocks.len());
        let reachable = if self.dead_predecessors.is_empty() {
            self.postorder_from(self.entry, false, &mut visited, &mut postorder);
            visited.clone()
        } else {
            let reachable = crate::reachable_blocks(self);
            self.postorder_from(self.entry, true, &mut visited, &mut postorder);
            reachable
        };
        for (id, _) in self.blocks.iter() {
            if !visited.contains(&id)
                && self.predecessors(id).is_empty()
                && self.dead_predecessors(id).is_empty()
            {
                self.postorder_from(id, true, &mut visited, &mut postorder);
            }
        }
        for (id, _) in self.blocks.iter() {
            if !visited.contains(&id) {
                self.postorder_from(id, true, &mut visited, &mut postorder);
            }
        }
        Traversal {
            postorder,
            reachable,
        }
    }

    /// Append to `order`, in postorder, every block `root` reaches that
    /// `visited` doesn't hold yet, marking each visited. Follows dead edges
    /// only if `dead_edges`.
    fn postorder_from(
        &self,
        root: BasicBlockId<'db>,
        dead_edges: bool,
        visited: &mut FxHashSet<BasicBlockId<'db>>,
        order: &mut Vec<BasicBlockId<'db>>,
    ) {
        // Iterative DFS with an explicit stack so deeply nested bodies do not
        // overflow the native stack. Cache each frame's successors once so
        // wide `Switch` terminators stay O(out_degree) rather than O(out_degree^2).
        let succs_of = |block: BasicBlockId<'db>| {
            let mut succs = self.successors(block);
            if dead_edges {
                succs.extend(self.blocks[block].dead_successor);
            }
            succs
        };
        let mut stack: Vec<(BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 4]>, usize)> =
            vec![(root, succs_of(root), 0)];
        visited.insert(root);
        while let Some((block, succs, child)) = stack.last_mut() {
            if *child < succs.len() {
                let next = succs[*child];
                *child += 1;
                if visited.insert(next) {
                    stack.push((next, succs_of(next), 0));
                }
            } else {
                order.push(*block);
                stack.pop();
            }
        }
    }
}

/// Every block of a [`Cfg`] in a deterministic postorder, with the blocks the
/// entry reaches, as [`Cfg::traversal`] computes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Traversal<'db> {
    /// Every block, once, in postorder.
    pub postorder: Vec<BasicBlockId<'db>>,
    /// The blocks reachable from [`Cfg::entry`].
    pub reachable: FxHashSet<BasicBlockId<'db>>,
}

impl<'db> Traversal<'db> {
    /// Whether the entry reaches `block`.
    pub fn is_reachable(&self, block: BasicBlockId<'db>) -> bool {
        self.reachable.contains(&block)
    }

    /// Every block in reverse postorder.
    pub fn reverse_postorder(&self) -> impl Iterator<Item = BasicBlockId<'db>> + '_ {
        self.postorder.iter().rev().copied()
    }
}

/// Recompute `predecessors` from the blocks' terminators. Called by the builder
/// once the graph is complete.
pub(crate) fn compute_predecessors<'db>(
    blocks: &Arena<BasicBlock<'db>>,
) -> ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>> {
    let mut preds: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>> =
        ArenaMap::default();
    for (id, _) in blocks.iter() {
        preds.insert(id, SmallVec::new());
    }
    for (id, block) in blocks.iter() {
        // `blocks.iter()` yields `id` in strictly ascending arena order, so
        // duplicate edges from the same block always appear at the end of
        // `list`, avoiding an O(in_degree) scan per edge.
        for succ in block.successors() {
            if let Some(list) = preds.get_mut(succ)
                && list.last() != Some(&id)
            {
                list.push(id);
            }
        }
    }
    preds
}

/// The dead predecessors of every block a dead edge ends at, as
/// [`Cfg::dead_predecessors`] holds them. Called by the builder once the
/// graph is complete.
pub(crate) fn compute_dead_predecessors<'db>(
    blocks: &Arena<BasicBlock<'db>>,
) -> FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>> {
    let mut preds: FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>> =
        FxHashMap::default();
    for (id, block) in blocks.iter() {
        if let Some(dead) = block.dead_successor {
            preds.entry(dead).or_default().push(id);
        }
    }
    preds
}

/// A freshly-allocated, empty (`Unreachable`-terminated) block whose
/// exceptions reach `exception`.
pub(crate) fn empty_block<'db>(exception: Option<BasicBlockId<'db>>) -> BasicBlock<'db> {
    BasicBlock::new(exception)
}
