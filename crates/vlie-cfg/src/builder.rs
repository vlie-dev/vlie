// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR → CFG lowering.
//!
//! [`cfg()`] walks a typed HIR [`Body`] and produces a basic-block [`Cfg`].
//! One LIFO worklist lowers expressions and statements in evaluation order.
//! Continuation tasks combine the blocks children leave behind. A diverging
//! Java expression leaves no continuation, so subsequent statements start in
//! predecessor-less blocks. A Kotlin jump continues in its dead successor.
//!
//! ## Exception modeling
//!
//! Every block made inside a `try` region has an exception edge to the
//! innermost handler, and the region's empty entry block has one too, so a
//! handler meets the state before the `try` with every state inside it, as
//! JLS 16.2.15 states for definite assignment and unassignment, whatever the
//! body contains. `finally` bodies are duplicated for the normal and
//! exceptional paths and for each abrupt exit, and each copy runs outside its
//! own `try`. See `project/specs/SPC-0620-control-flow-and-dataflow.md`.

mod branch;
mod exception;
mod expr;
mod tasks;

use self::branch::{MatchState, WhenTest};
use self::exception::{FinallyRoute, TryState};
use self::tasks::{ConditionTargets, Jump, Task};

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use smol_str::SmolStr;
use vlie_hir::{
    BindingId, Body, BodyScopes, BodyWithSourceMap, Expr, ExprId, ForEachOp, LabelId, Pat, PatId,
    ReturnScope, Stmt,
};

use crate::SwitchCoverage;
use crate::cfg::{
    BasicBlock, BasicBlockId, Cfg, CfgOp, NestedGraph, Terminator, compute_dead_predecessors,
    compute_predecessors, empty_block,
};

/// Build a control-flow graph for `body`.
///
/// `scopes` is the body's scope tree (from `BodyWithSourceMap`); it is used to
/// resolve single-segment `Expr::Path` reads/writes to their local
/// [`BindingId`], since raw HIR represents local references as paths rather than
/// `Expr::LocalRef`.
///
/// Functions without a body (`body.body_expr == None`) yield a trivial
/// `entry → exit` graph.
///
/// `switches` names the switches that complete normally only through their
/// arms, with no edge from the selector past them (JLS 14.22), and those whose
/// last group's end gives the code after them no assignment state.
pub fn cfg<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    constants: &vlie_resolve::constant::BodyConstants<'db>,
    switches: &SwitchCoverage<'db>,
) -> Cfg<'db> {
    build_body(CfgBuilder::new(
        body,
        scopes,
        constants,
        &switches.expected_exhaustive,
        &switches.uncovered_groups,
        tracked_locals(body),
    ))
}

/// The inference-derived facts needed by a Kotlin graph.
#[derive(Default)]
pub(crate) struct KotlinInputs<'db> {
    pub(crate) exhaustive: FxHashSet<ExprId<'db>>,
    /// The `when`s with a subject and no `else` that have a value without a
    /// branch, each with whether the subject's domain is finite.
    pub(crate) missing_cases: Vec<(ExprId<'db>, bool)>,
    pub(crate) nothing_calls: FxHashSet<ExprId<'db>>,
    /// Call expressions whose selected callee is a value binding in this body.
    pub(crate) value_callees: FxHashMap<ExprId<'db>, BindingId<'db>>,
}

/// The graph of a Kotlin body: [`cfg`]'s lowering, with a dead edge
/// ([`BasicBlock::dead_successor`](crate::BasicBlock::dead_successor)) from
/// each block a jump or a call in `nothing_calls` ends to a dead block,
/// where lowering continues with the rest of its expression and then
/// the next statement. The assignment analyses check that code from the state the
/// jump leaves, as kotlinc does. A Java graph has no dead edge: a jump has no
/// continuation, and dead code starts from the vacuous state of JLS 16.
pub(crate) fn kotlin_cfg<'db>(
    source: &BodyWithSourceMap<'db>,
    assignment_rebinds: &dyn Fn(ExprId<'db>, BindingId<'db>) -> bool,
    called_in_place: &dyn Fn(ExprId<'db>) -> bool,
    nonlocal_loop_jumps: &dyn Fn(ExprId<'db>) -> Vec<vlie_hir::NonLocalLoopJump<'db>>,
    inputs: &KotlinInputs<'db>,
) -> Cfg<'db> {
    let constants = Default::default();
    let uncovered_groups = Default::default();
    let call_labels = source.body.call_argument_labels().collect();
    let mut builder = CfgBuilder::new(
        &source.body,
        &source.scopes,
        &constants,
        &inputs.exhaustive,
        &uncovered_groups,
        tracked_locals(&source.body),
    );
    builder.kotlin = Some(KotlinFlow {
        assignment_rebinds,
        called_in_place,
        nonlocal_loop_jumps,
        nothing_calls: &inputs.nothing_calls,
        value_callees: &inputs.value_callees,
        source,
        call_labels: &call_labels,
        literals: Vec::new(),
        finallys: Vec::new(),
    });
    build_body(builder)
}

fn build_body<'db>(builder: CfgBuilder<'_, 'db>) -> Cfg<'db> {
    let (mut cfg, declared) = builder.build();
    share_declared_with_value(&mut cfg, &Arc::new(declared));
    crate::counters::CFGS_BUILT.incr();
    crate::counters::BASIC_BLOCKS.add(cfg.blocks.len() as u64);
    cfg
}

/// Every binding of `body`, in arena order: the locals dataflow tracks
/// (parameters, `let`/`var`, pattern, and catch bindings), each at its
/// arena index.
fn tracked_locals<'db>(body: &Body<'db>) -> Arc<[BindingId<'db>]> {
    body.bindings.iter().map(|(id, _)| id).collect()
}

/// Give `cfg` and the graph of every lambda it holds, at any depth, the
/// body's one set of locals their declaration assigns.
fn share_declared_with_value<'db>(cfg: &mut Cfg<'db>, declared: &Arc<FxHashSet<BindingId<'db>>>) {
    let mut pending = vec![cfg];
    while let Some(graph) = pending.pop() {
        graph.declared_with_value = declared.clone();
        pending.extend(graph.nested.iter_mut().map(|nested| &mut nested.graph));
    }
}

struct LoopFrame<'db> {
    expr: ExprId<'db>,
    label: Option<LabelId>,
    continue_target: BasicBlockId<'db>,
    break_target: BasicBlockId<'db>,
    /// `finally_stack` depth at loop entry. A `break`/`continue` targeting this
    /// loop must run the `finally` blocks pushed after the loop was entered
    /// (`finally_stack[finally_depth..]`) before jumping.
    finally_depth: usize,
    /// Push order, shared with [`SwitchBreakFrame`], so an unlabeled `break`
    /// can tell which of a loop or a switch statement is innermost when both
    /// are on the stack.
    seq: usize,
}

/// A `switch` *statement*'s break target — JLS `break` (unlike `continue`)
/// exits the nearest enclosing loop **or** switch, whichever is innermost.
/// Pushed only for statement switches (never expressions, which use `yield`
/// via `switch_join_stack` instead).
struct SwitchBreakFrame<'db> {
    target: BasicBlockId<'db>,
    finally_depth: usize,
    seq: usize,
}

/// A pending `finally` block that an abrupt exit (`break`/`continue`/`return`)
/// leaving its `try` must run before reaching its target.
struct FinallyFrame<'db> {
    finally_expr: ExprId<'db>,
    // Each depth marks the end of the scope visible at the finally's source.
    handler_depth: usize,
    loop_depth: usize,
    switch_break_depth: usize,
    labeled_block_depth: usize,
    switch_join_depth: usize,
}

/// A labeled block's break target. JLS §14.15 lets `break label` name *any*
/// enclosing labeled statement, not only a loop or switch — `outer: { … break
/// outer; … }` is an ordinary Java idiom for an early exit, and a labeled
/// `do`/`while` whose label the loop itself did not claim lands here too.
/// Never a `continue` target: §14.16 restricts `continue` to loops.
struct LabeledBlockFrame<'db> {
    label: LabelId,
    break_target: BasicBlockId<'db>,
    finally_depth: usize,
}

struct CfgBuilder<'a, 'db> {
    body: &'a Body<'db>,
    scopes: &'a BodyScopes<'db>,
    /// The body's constant expressions (JLS 15.29), which decide a constant
    /// condition's folding and vacuous edges.
    constants: &'a vlie_resolve::constant::BodyConstants<'db>,
    /// Switches with no edge past their arms; see [`cfg`].
    expected_exhaustive: &'a FxHashSet<ExprId<'db>>,
    /// See [`SwitchCoverage::uncovered_groups`].
    uncovered_groups: &'a FxHashSet<ExprId<'db>>,
    tasks: Vec<Task<'a, 'db>>,
    /// The current expression's entry or the result left by its children.
    current: Option<BasicBlockId<'db>>,
    blocks: Arena<BasicBlock<'db>>,
    entry: BasicBlockId<'db>,
    exit: BasicBlockId<'db>,
    expr_block_map: FxHashMap<ExprId<'db>, BasicBlockId<'db>>,
    expr_copy_blocks: FxHashMap<ExprId<'db>, SmallVec<[BasicBlockId<'db>; 1]>>,
    loop_stack: Vec<LoopFrame<'db>>,
    /// Break targets for enclosing switch *statements* — see [`SwitchBreakFrame`].
    switch_break_stack: Vec<SwitchBreakFrame<'db>>,
    /// Push-order counter shared by `loop_stack` and `switch_break_stack`, so an
    /// unlabeled `break` can find whichever of the two is innermost.
    next_break_seq: usize,
    /// Stack of exception-handler target blocks.
    handler_stack: Vec<BasicBlockId<'db>>,
    /// Stack of enclosing `try … finally` blocks. An abrupt exit
    /// (`break`/`continue`/`return`) that leaves one or more of these must run
    /// their `finally` bodies, in innermost-first order, before reaching its
    /// target — otherwise the `finally` block would be unreachable.
    finally_stack: Vec<FinallyFrame<'db>>,
    /// Stack of enclosing labeled blocks — see
    /// [`LabeledBlockFrame`].
    labeled_block_stack: Vec<LabeledBlockFrame<'db>>,
    /// Stack of switch-*expression* join blocks — the target a
    /// `yield` diverges to. The `bool` records whether a `yield` actually
    /// targeted it. Only pushed for expression switches.
    switch_join_stack: Vec<(BasicBlockId<'db>, bool)>,
    /// Block-bodied arms of a switch *expression* that control leaves the
    /// switch from, each with its switch expression ([`Cfg::switch_arm_blocks`]).
    switch_arm_blocks: Vec<(ExprId<'db>, ExprId<'db>)>,
    /// Switch-*expression* nodes with no result expression (no expression
    /// arm and no `yield`): a `SwitchExpressionNoResultExpressions` error.
    switch_no_result: Vec<ExprId<'db>>,
    /// Each Java switch *expression*'s block that dispatches on the selector
    /// and its join block, an inner switch before the one around it, for
    /// [`CfgBuilder::continue_past_switch_expressions`].
    switch_joins: Vec<(BasicBlockId<'db>, BasicBlockId<'db>)>,
    /// See [`Cfg::locals`].
    locals: Arc<[BindingId<'db>]>,
    /// See [`Cfg::declared_with_value`]. A lambda's builder takes the set
    /// over while it lowers the lambda and hands it back, so the set grows
    /// once over the whole body and is never copied.
    declared_with_value: FxHashSet<BindingId<'db>>,
    /// The expression the graph lowers: the body's, or a lambda's body.
    root: Option<ExprId<'db>>,
    /// The parameters assigned on entry: the body's, or a lambda's.
    params: &'a [PatId<'db>],
    /// See [`Cfg::nested`].
    nested: Vec<NestedGraph<'db>>,
    /// See [`Cfg::lambda_body`].
    lambda_body: bool,
    /// See [`Cfg::nonlocal_exits`].
    nonlocal_exits: Vec<(ExprId<'db>, BasicBlockId<'db>)>,
    /// Each `return` of a Kotlin lambda, or of one in it, that leaves the
    /// graph for one around it, with the lambda it returns from, or `None`
    /// when it returns from the function around them all.
    outer_returns: Vec<(ExprId<'db>, Option<ExprId<'db>>)>,
    /// The lambda whose body the graph lowers, if it is one's.
    enclosing_lambda: Option<ExprId<'db>>,
    kotlin: Option<KotlinFlow<'a, 'db>>,
}

struct KotlinFlow<'a, 'db> {
    /// Every `try` with a `finally`, for
    /// [`CfgBuilder::cut_uncompleted_finallys`].
    finallys: Vec<NormalFinally<'db>>,
    /// Whether the compound assignment, `binding op= value`, writes a new
    /// value to `binding`, rather than mutating the value it holds through
    /// an assignment operator such as `plusAssign`.
    assignment_rebinds: &'a dyn Fn(ExprId<'db>, BindingId<'db>) -> bool,
    /// Whether the lambda is run at least once before the call it is passed
    /// to completes ([`crate::NestedGraph::called_in_place`]).
    called_in_place: &'a dyn Fn(ExprId<'db>) -> bool,
    nonlocal_loop_jumps: &'a dyn Fn(ExprId<'db>) -> Vec<vlie_hir::NonLocalLoopJump<'db>>,
    /// Calls whose inferred return type is non-null Nothing.
    nothing_calls: &'a FxHashSet<ExprId<'db>>,
    /// Selected local values read implicitly by call expressions.
    value_callees: &'a FxHashMap<ExprId<'db>, BindingId<'db>>,
    source: &'a BodyWithSourceMap<'db>,
    /// The function each unlabeled lambda is an argument of
    /// ([`Body::call_argument_labels`]). Its name shadows an equal `label@`
    /// further out, so a `return` to a written label reads it too.
    call_labels: &'a FxHashMap<ExprId<'db>, &'a SmolStr>,
    /// The function literals around the code being lowered, outermost first.
    /// The last one is the one whose graph this is.
    literals: Vec<(ExprId<'db>, ReturnScope)>,
}

impl<'db> KotlinFlow<'_, 'db> {
    /// Whether the `break` or `continue` `jump` names a label nothing around
    /// it has. Its `label` is `None`, as an unlabeled jump's is.
    fn names_unknown_label(&self, jump: ExprId<'db>) -> bool {
        (self.source.source_map.unresolved_jump_label(&jump)).is_some()
    }

    /// Take over the function literals around the code, with `literal`, whose
    /// body is lowered next, for the innermost.
    fn enter_literal(&mut self, literal: ExprId<'db>) -> Vec<(ExprId<'db>, ReturnScope)> {
        let call_label = self.call_labels.get(&literal).copied();
        let mut literals = std::mem::take(&mut self.literals);
        literals.push((
            literal,
            self.source.kotlin_return_scope(literal, call_label),
        ));
        literals
    }
}

/// The copy of a `finally` that runs when its `try` completes normally.
struct NormalFinally<'db> {
    /// The block the `try` starts in.
    try_entry: BasicBlockId<'db>,
    /// The copy's first block, which the body and each `catch` complete into.
    entry: BasicBlockId<'db>,
    /// The copy's last block, which continues to the code after the `try`.
    end: BasicBlockId<'db>,
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    fn new(
        body: &'a Body<'db>,
        scopes: &'a BodyScopes<'db>,
        constants: &'a vlie_resolve::constant::BodyConstants<'db>,
        expected_exhaustive: &'a FxHashSet<ExprId<'db>>,
        uncovered_groups: &'a FxHashSet<ExprId<'db>>,
        locals: Arc<[BindingId<'db>]>,
    ) -> Self {
        let mut blocks = Arena::new();
        let entry = blocks.alloc(empty_block(None));
        let exit = blocks.alloc(empty_block(None));
        Self {
            body,
            scopes,
            constants,
            expected_exhaustive,
            uncovered_groups,
            tasks: Vec::new(),
            current: Some(entry),
            blocks,
            entry,
            exit,
            expr_block_map: FxHashMap::default(),
            expr_copy_blocks: FxHashMap::default(),
            loop_stack: Vec::new(),
            switch_break_stack: Vec::new(),
            next_break_seq: 0,
            handler_stack: Vec::new(),
            finally_stack: Vec::new(),
            labeled_block_stack: Vec::new(),
            switch_join_stack: Vec::new(),
            switch_arm_blocks: Vec::new(),
            switch_no_result: Vec::new(),
            switch_joins: Vec::new(),
            locals,
            declared_with_value: FxHashSet::default(),
            root: body.body_expr,
            params: &body.params,
            nested: Vec::new(),
            lambda_body: false,
            nonlocal_exits: Vec::new(),
            outer_returns: Vec::new(),
            enclosing_lambda: None,
            kotlin: None,
        }
    }

    /// Cut the code after a Kotlin `try`-`finally` that control reaches but
    /// never completes, such as `try { return 1 } finally { … }`, from the
    /// `finally`. kotlinc runs one copy of the `finally` for every path, and
    /// no path leaves it for that code, so it starts there from no facts:
    /// the vacuous state.
    fn cut_uncompleted_finallys(&mut self) {
        let Some(flow) = &mut self.kotlin else {
            return;
        };
        let finallys = std::mem::take(&mut flow.finallys);
        if finallys.is_empty() {
            return;
        }
        let mut reached = FxHashSet::default();
        self.reach_from(self.entry, &mut reached);
        for f in finallys {
            if reached.contains(&f.try_entry) && !reached.contains(&f.entry) {
                self.set_terminator(f.end, Terminator::Unreachable);
            }
        }
    }

    /// Continue past each Java switch expression whose selector is reached and
    /// whose join block isn't: it has no arm, or every arm ends in a jump or
    /// an endless loop. An expression ends no path, whatever its arms do, so
    /// JLS 14.22 and javac's `Flow.AliveAnalyzer` take the code after it as
    /// reachable. No arm gives that code a state, so it starts from the
    /// vacuous one, as javac's `Flow.AssignAnalyzer` starts it.
    fn continue_past_switch_expressions(&mut self) {
        let joins = std::mem::take(&mut self.switch_joins);
        if joins.is_empty() {
            return;
        }
        let mut reached = FxHashSet::default();
        self.reach_from(self.entry, &mut reached);
        // An edge added for one switch can make a later one's selector or the
        // join of the switch around it reachable, and the order of `joins`
        // has both after it.
        for (dispatch, join) in joins {
            if !reached.contains(&dispatch) || reached.contains(&join) {
                continue;
            }
            let handler = self.blocks[join].exception;
            let vacuous = self.blocks.alloc(empty_block(handler));
            self.emit(vacuous, CfgOp::Vacuous);
            self.set_goto(vacuous, join);
            if let Terminator::Switch { default, .. } = &mut self.blocks[dispatch].terminator {
                *default = Some(vacuous);
            }
            self.reach_from(vacuous, &mut reached);
        }
    }

    /// Add to `reached` the blocks `start` leads to through blocks that
    /// aren't in it.
    fn reach_from(&self, start: BasicBlockId<'db>, reached: &mut FxHashSet<BasicBlockId<'db>>) {
        let mut pending = vec![start];
        while let Some(block) = pending.pop() {
            if reached.insert(block) {
                pending.extend(self.blocks[block].successors());
            }
        }
    }

    /// The graph, with `declared_with_value` the set given, which a body's
    /// graph shares with its lambdas' graphs once every one is built.
    fn finish(
        mut self,
        declared_with_value: Arc<FxHashSet<BindingId<'db>>>,
    ) -> (Cfg<'db>, FxHashSet<BindingId<'db>>) {
        self.cut_uncompleted_finallys();
        self.continue_past_switch_expressions();
        let predecessors = compute_predecessors(&self.blocks);
        let dead_predecessors = compute_dead_predecessors(&self.blocks);

        // Parameter bindings are definitely assigned on entry.
        let mut params = Vec::new();
        for &pat in self.params.iter() {
            collect_pat_bindings(self.body, pat, &mut |b| params.push(b));
        }
        let context_params = if let Some(lambda) = self.enclosing_lambda {
            match &self.body.exprs[lambda] {
                Expr::Lambda {
                    signature: Some(signature),
                    ..
                } => &*signature.context_params,
                _ => &[],
            }
        } else {
            &self.body.context_params
        };
        for (pat, _) in context_params {
            collect_pat_bindings(self.body, *pat, &mut |b| params.push(b));
        }
        // An accessor's `field` holds a value whenever the accessor runs.
        params.extend(self.body.backing_field.filter(|_| !self.lambda_body));
        let mut params: Vec<usize> = params
            .into_iter()
            .filter_map(|b| {
                let index = u32::from(b.into_raw()) as usize;
                (self.locals.get(index) == Some(&b)).then_some(index)
            })
            .collect();
        params.sort_unstable();
        params.dedup();

        let cfg = Cfg {
            blocks: self.blocks,
            entry: self.entry,
            exit: self.exit,
            predecessors,
            dead_predecessors,
            expr_block_map: self.expr_block_map,
            expr_copy_blocks: self.expr_copy_blocks,
            locals: self.locals,
            params: params.into_boxed_slice(),
            declared_with_value,
            switch_arm_blocks: self.switch_arm_blocks.into_boxed_slice(),
            switch_no_result: self.switch_no_result.into_boxed_slice(),
            nested: self.nested.into_boxed_slice(),
            lambda_body: self.lambda_body,
            nonlocal_exits: self.nonlocal_exits.into_boxed_slice(),
        };
        (cfg, self.declared_with_value)
    }

    // ---- block helpers -------------------------------------------------

    /// A block holding [`CfgOp::Vacuous`] that continues to `to`: the edge a
    /// constant condition can't take.
    fn vacuous_edge(&mut self, to: BasicBlockId<'db>) -> BasicBlockId<'db> {
        let block = self.new_block();
        self.emit(block, CfgOp::Vacuous);
        self.set_goto(block, to);
        block
    }

    /// A new block, whose exceptions reach the innermost active handler.
    fn new_block(&mut self) -> BasicBlockId<'db> {
        let handler = self.handler_stack.last().copied();
        self.blocks.alloc(empty_block(handler))
    }

    fn emit(&mut self, block: BasicBlockId<'db>, op: CfgOp<'db>) {
        self.blocks[block].ops.push(op);
    }

    /// Emit `b`'s declaration, and its assignment when the declaration gives
    /// it a value (`value`, the initializer or the construct that binds it).
    fn declare(&mut self, block: BasicBlockId<'db>, b: BindingId<'db>, value: Option<ExprId<'db>>) {
        self.emit(block, CfgOp::Declare(b));
        if let Some(v) = value {
            self.declared_with_value.insert(b);
            self.emit(block, CfgOp::Write(b, v));
        }
    }

    /// Set `block`'s terminator. Only the builder calls this, and only on a
    /// block whose terminator is still the default `Unreachable`, or to cut
    /// one ([`Self::cut_uncompleted_finallys`]).
    fn set_terminator(&mut self, block: BasicBlockId<'db>, term: Terminator<'db>) {
        self.blocks[block].terminator = term;
    }

    fn set_goto(&mut self, from: BasicBlockId<'db>, to: BasicBlockId<'db>) {
        self.blocks[from].terminator = Terminator::Goto(to);
    }

    /// Allocate a join block, wire every falling-through continuation to it, and
    /// return it — unless *all* continuations diverged, in which case there is
    /// no reachable continuation.
    fn join(&mut self, conts: &[Option<BasicBlockId<'db>>]) -> Option<BasicBlockId<'db>> {
        if conts.iter().all(Option::is_none) {
            return None;
        }
        let join = self.new_block();
        for b in conts.iter().flatten() {
            self.set_goto(*b, join);
        }
        Some(join)
    }

    /// Resolve `expr` to the local [`BindingId`] it references, if any. Handles
    /// both the rare `Expr::LocalRef` and the common single-segment `Expr::Path`
    /// (resolved against the scope tree). Multi-segment paths, fields, and
    /// globals resolve to `None`.
    fn local_of(&self, expr: ExprId<'db>) -> Option<BindingId<'db>> {
        match &self.body.exprs[expr] {
            Expr::LocalRef(b) => Some(*b),
            Expr::Path(p) if p.segments.len() == 1 => self
                .scopes
                .bindings_named(self.scopes.scope_of(expr), &p.segments[0])
                .map(|(_, binding)| binding)
                .find(|&binding| {
                    self.kotlin.as_ref().is_none_or(|flow| {
                        !flow.source.source_map.is_kotlin_local_function(binding)
                    })
                })
                .or_else(|| self.property_under_construction(&p.segments[0])),
            Expr::FieldAccess { receiver, name }
                if self.is_instance_under_construction(*receiver) =>
            {
                self.property_under_construction(name)
            }
            _ => None,
        }
    }

    /// Whether `expr` is `this`, or `this@C` in the initialization of `C`.
    fn is_instance_under_construction(&self, expr: ExprId<'db>) -> bool {
        match &self.body.exprs[expr] {
            Expr::This { qualifier } => {
                qualifier.is_none() || *qualifier == self.body.initialized_class
            }
            _ => false,
        }
    }

    /// The property `name` that this body, a Kotlin class's initialization,
    /// initializes. A lambda may run after the initialization, so what it
    /// reads and writes is the finished instance's member.
    fn property_under_construction(&self, name: &str) -> Option<BindingId<'db>> {
        if self.lambda_body {
            return None;
        }
        self.body.property_named(name)
    }

    fn loop_frame(&self, label: Option<LabelId>) -> Option<&LoopFrame<'db>> {
        match label {
            // Labeled jump: find the matching frame by label identity.
            Some(l) => self.loop_stack.iter().rev().find(|f| f.label == Some(l)),
            // Unlabeled jump: innermost loop.
            None => self.loop_stack.last(),
        }
    }

    /// The next shared push-order number for a loop or switch-statement break
    /// frame (see `seq` on [`LoopFrame`]/[`SwitchBreakFrame`]).
    fn alloc_break_seq(&mut self) -> usize {
        let seq = self.next_break_seq;
        self.next_break_seq += 1;
        seq
    }

    /// The target block and `finally_stack` depth an unlabeled or labeled
    /// `break` should jump to. Unlike `continue` (loops only), `break` exits
    /// the nearest enclosing loop *or* switch statement — whichever was
    /// entered more recently, per `seq`. A labeled break targets its loop
    /// or labeled block.
    fn break_frame(&self, label: Option<LabelId>) -> Option<(BasicBlockId<'db>, usize)> {
        if label.is_some() {
            // A named `break` targets the enclosing loop of that name, or —
            // JLS §14.15 allows any labeled statement — the labeled block.
            return self
                .loop_frame(label)
                .map(|f| (f.break_target, f.finally_depth))
                .or_else(|| {
                    self.labeled_block_stack
                        .iter()
                        .rev()
                        .find(|f| Some(f.label) == label)
                        .map(|f| (f.break_target, f.finally_depth))
                });
        }
        match (self.loop_stack.last(), self.switch_break_stack.last()) {
            (Some(l), Some(s)) if l.seq > s.seq => Some((l.break_target, l.finally_depth)),
            (Some(l), None) => Some((l.break_target, l.finally_depth)),
            (_, Some(s)) => Some((s.target, s.finally_depth)),
            (None, None) => None,
        }
    }

    /// Whether `init` takes the next element of an enhanced `for`, which
    /// gives the loop's variable its value.
    fn is_for_each_step(&self, init: ExprId<'db>) -> bool {
        matches!(
            self.body.exprs[init],
            Expr::ForEach {
                op: ForEachOp::Next,
                ..
            }
        )
    }

    /// The locals a block declares at statement level, through the unlabeled
    /// blocks its statements lower to: a colon-form `case` group holds each
    /// declaration as an expression statement wrapping its `Let`s.
    fn block_declared_locals(&self, block: ExprId<'db>) -> Vec<BindingId<'db>> {
        let mut out = Vec::new();
        let mut pending = vec![block];
        while let Some(expr) = pending.pop() {
            let Expr::Block {
                stmts, label: None, ..
            } = &self.body.exprs[expr]
            else {
                continue;
            };
            for &stmt in stmts.iter() {
                match self.body.stmts[stmt] {
                    Stmt::Let { pat, .. } => out.extend(self.pat_bindings(pat)),
                    Stmt::Expr(e) => pending.push(e),
                }
            }
        }
        out
    }

    fn pat_bindings(&self, pat: PatId<'db>) -> SmallVec<[BindingId<'db>; 2]> {
        let mut out = SmallVec::new();
        collect_pat_bindings(self.body, pat, &mut |b| out.push(b));
        out
    }

    fn pat_is_irrefutable(&self, pat: PatId<'db>) -> bool {
        let mut stack = vec![pat];
        while let Some(pat) = stack.pop() {
            match &self.body.pats[pat] {
                Pat::Wild | Pat::Bind { subpat: None, .. } | Pat::Path(_) => return true,
                // A `default:` label merged with preceding fallthrough labels into
                // `case A: case B: default:` lowers to `Pat::Or([A, B, Wild])` — the
                // group is irrefutable as soon as any alternative is, not just when
                // the whole pattern is bare `Wild` at the top level.
                Pat::Or(pats) => stack.extend(pats.iter().copied()),
                _ => {}
            }
        }
        false
    }
}

/// Collect every [`BindingId`] introduced by `pat`, invoking `f` for each in
/// source order.
fn collect_pat_bindings<'db>(
    body: &Body<'db>,
    pat: PatId<'db>,
    f: &mut impl FnMut(BindingId<'db>),
) {
    walk_pat_bindings(&body.pats, pat, f);
}

/// The walk behind [`collect_pat_bindings`], over the pattern arena alone. Uses
/// an explicit worklist so nesting depth cannot overflow the native stack.
fn walk_pat_bindings<'db>(
    pats: &Arena<Pat<'db>>,
    pat: PatId<'db>,
    f: &mut impl FnMut(BindingId<'db>),
) {
    let mut stack = vec![pat];
    while let Some(pat) = stack.pop() {
        match &pats[pat] {
            Pat::Missing | Pat::Wild | Pat::Path(_) | Pat::Literal(_) => {}
            Pat::Bind { binding, subpat } => {
                f(*binding);
                stack.extend(*subpat);
            }
            Pat::TypeTest { binding, .. } => {
                if let Some(b) = binding {
                    f(*b);
                }
            }
            // Fields are pushed reversed so the first field pops first.
            Pat::Destructure { fields, .. } => stack.extend(fields.iter().rev().copied()),
            // Bindings are shared across or-alternatives; collect from the first.
            Pat::Or(pats) => stack.extend(pats.first().copied()),
        }
    }
}

#[cfg(test)]
mod tests {
    use la_arena::Arena;
    use smol_str::SmolStr;
    use vlie_hir::{Binding, Pat};

    use super::*;

    fn bind<'db>(bindings: &mut Arena<Binding<'db>>, name: &str) -> BindingId<'db> {
        bindings.alloc(Binding {
            name: SmolStr::new(name),
            is_mutable: false,
            annotations: Box::new([]),
        })
    }

    #[test]
    fn deeply_nested_destructure_collects_bindings_in_source_order() {
        const DEPTH: usize = 20_000;
        let mut pats = Arena::new();
        let mut bindings = Arena::new();
        let mut expected = Vec::new();
        // Innermost pattern first; each level is `Destructure[Bind(b_i), inner]`
        // so bindings appear outermost-first in source order.
        let mut inner = pats.alloc(Pat::Wild);
        let mut levels = Vec::new();
        for _ in 0..DEPTH {
            let b = bind(&mut bindings, "x");
            let leaf = pats.alloc(Pat::Bind {
                binding: b,
                subpat: None,
            });
            inner = pats.alloc(Pat::Destructure {
                type_ref: None,
                fields: Box::new([leaf, inner]),
            });
            levels.push(b);
        }
        expected.extend(levels.iter().rev().copied());

        let mut got = Vec::new();
        walk_pat_bindings(&pats, inner, &mut |b| got.push(b));
        assert_eq!(got, expected);
    }

    #[test]
    fn or_pattern_collects_first_alternative_only() {
        let mut pats = Arena::new();
        let mut bindings = Arena::new();
        let a = bind(&mut bindings, "a");
        let b = bind(&mut bindings, "b");
        let pa = pats.alloc(Pat::Bind {
            binding: a,
            subpat: None,
        });
        let pb = pats.alloc(Pat::Bind {
            binding: b,
            subpat: None,
        });
        let or = pats.alloc(Pat::Or(Box::new([pa, pb])));
        let mut got = Vec::new();
        walk_pat_bindings(&pats, or, &mut |x| got.push(x));
        assert_eq!(got, vec![a]);
    }
}
