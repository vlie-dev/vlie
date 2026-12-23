// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR → CFG lowering.
//!
//! [`cfg()`] walks a typed HIR [`Body`] and produces a basic-block [`Cfg`].
//! Lowering is structural: each `lower_*` returns the *continuation* block where
//! control falls through, or `None` when the construct diverges
//! (`return`/`throw`/`break`/`continue`/infinite loop). Code after a divergence
//! is still lowered into fresh predecessor-less blocks so reachability can flag
//! it as dead. In a Kotlin graph a jump's continuation is its dead successor,
//! one such block, so what follows the jump is lowered there.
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

use la_arena::Arena;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use vlie_hir::{
    BinaryOp, BindingId, Body, BodyScopes, ClassRefTarget, Expr, ExprId, ForEachOp, LabelId, Pat,
    PatId, Stmt, UnaryOp,
};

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
/// `expected_exhaustive` holds the switches that complete normally only
/// through their arms, with no edge from the selector past them (JLS 14.22).
pub fn cfg<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    constants: &vlie_resolve::constant::BodyConstants<'db>,
    expected_exhaustive: &FxHashSet<ExprId<'db>>,
) -> Cfg<'db> {
    build_body(CfgBuilder::new(
        body,
        scopes,
        constants,
        expected_exhaustive,
    ))
}

/// The graph of a Kotlin body: [`cfg`]'s lowering, with a dead edge
/// ([`BasicBlock::dead_successor`](crate::BasicBlock::dead_successor)) from
/// each block a jump ends to a dead block, where lowering continues with
/// whatever follows the jump: the rest of its expression, then the next
/// statement. The assignment analyses check that code from the state the
/// jump leaves, as kotlinc does. A Java graph has no dead edge: a jump has no
/// continuation, and dead code starts from the vacuous state of JLS 16.
pub(crate) fn kotlin_cfg<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    compound_assign_rebinds: &dyn Fn(ExprId<'db>, BindingId<'db>) -> bool,
) -> Cfg<'db> {
    let constants = Default::default();
    let exhaustive = Default::default();
    let mut builder = CfgBuilder::new(body, scopes, &constants, &exhaustive);
    builder.kotlin = Some(KotlinFlow {
        compound_assign_rebinds,
        finallys: Vec::new(),
    });
    build_body(builder)
}

fn build_body<'db>(mut builder: CfgBuilder<'_, 'db>) -> Cfg<'db> {
    builder.build();
    let cfg = builder.finish();
    crate::counters::CFGS_BUILT.incr();
    crate::counters::BASIC_BLOCKS.add(cfg.blocks.len() as u64);
    cfg
}

struct LoopFrame<'db> {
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
    /// `handler_stack` depth outside the `try`: a copy of the `finally` runs
    /// outside its own `try`, so its exceptions reach only the handlers below.
    handler_depth: usize,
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

/// The parts of an [`Expr::Try`].
struct TryParts<'a, 'db> {
    body: ExprId<'db>,
    catches: &'a [vlie_hir::CatchClause<'db>],
    finally: Option<ExprId<'db>>,
    /// Whether `finally` closes a resource, and so suppresses what it throws
    /// while an exception is on its way (JLS 14.20.3.1).
    closes_resource: bool,
}

struct CfgBuilder<'a, 'db> {
    body: &'a Body<'db>,
    scopes: &'a BodyScopes<'db>,
    /// The body's constant expressions (JLS 15.29), which decide a constant
    /// condition's folding and vacuous edges.
    constants: &'a vlie_resolve::constant::BodyConstants<'db>,
    /// Switches with no edge past their arms; see [`cfg`].
    expected_exhaustive: &'a FxHashSet<ExprId<'db>>,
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
    /// Innermost-first stack of exception-handler target blocks.
    handler_stack: Vec<BasicBlockId<'db>>,
    /// Innermost-first stack of enclosing `try … finally` blocks. An abrupt exit
    /// (`break`/`continue`/`return`) that leaves one or more of these must run
    /// their `finally` bodies, in innermost-first order, before reaching its
    /// target — otherwise the `finally` block would be unreachable.
    finally_stack: Vec<FinallyFrame<'db>>,
    /// Innermost-first stack of enclosing labeled blocks — see
    /// [`LabeledBlockFrame`].
    labeled_block_stack: Vec<LabeledBlockFrame<'db>>,
    /// Innermost-first stack of switch-*expression* join blocks — the target a
    /// `yield` diverges to. The `bool` records whether a `yield` actually
    /// targeted it. Only pushed for expression switches.
    switch_join_stack: Vec<(BasicBlockId<'db>, bool)>,
    /// Block-bodied arms of a switch *expression* that control leaves the
    /// switch from, each with its switch expression ([`Cfg::switch_arm_blocks`]).
    switch_arm_blocks: Vec<(ExprId<'db>, ExprId<'db>)>,
    /// Switch-*expression* nodes whose join is unreachable — no arm yields a
    /// value (every arm throws/returns): a `SwitchExpressionNoResultExpressions`
    /// error.
    switch_no_result: Vec<ExprId<'db>>,
    /// See [`Cfg::declared_with_value`].
    declared_with_value: FxHashSet<BindingId<'db>>,
    /// The expression the graph lowers: the body's, or a lambda's body.
    root: Option<ExprId<'db>>,
    /// The parameters assigned on entry: the body's, or a lambda's.
    params: &'a [PatId<'db>],
    /// See [`Cfg::nested`].
    nested: Vec<NestedGraph<'db>>,
    /// See [`Cfg::lambda_body`].
    lambda_body: bool,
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
    compound_assign_rebinds: &'a dyn Fn(ExprId<'db>, BindingId<'db>) -> bool,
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
    ) -> Self {
        let mut blocks = Arena::new();
        let entry = blocks.alloc(empty_block(None));
        let exit = blocks.alloc(empty_block(None));
        Self {
            body,
            scopes,
            constants,
            expected_exhaustive,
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
            declared_with_value: FxHashSet::default(),
            root: body.body_expr,
            params: &body.params,
            nested: Vec::new(),
            lambda_body: false,
            enclosing_lambda: None,
            kotlin: None,
        }
    }

    fn build(&mut self) {
        let mut entry = self.entry;
        let exit = self.exit;
        let body = self.body;
        let defaults = match self.enclosing_lambda.map(|lambda| &body.exprs[lambda]) {
            Some(Expr::Lambda {
                signature: Some(signature),
                ..
            }) => &signature.param_defaults[..],
            Some(_) => &[],
            None => &body.param_defaults[..],
        };
        for &(_, default) in defaults {
            entry = self.lower_param_default(default, entry);
        }
        match self.root {
            Some(body_expr) => {
                if let Some(cont) = self.lower_expr(body_expr, entry) {
                    self.set_goto(cont, exit);
                }
            }
            None => self.set_goto(entry, exit),
        }
    }

    /// Lower a parameter's default value, which only a call that omits the
    /// argument evaluates, and return where both kinds of call go on.
    fn lower_param_default(
        &mut self,
        default: ExprId<'db>,
        from: BasicBlockId<'db>,
    ) -> BasicBlockId<'db> {
        let omitted = self.new_block();
        let join = self.new_block();
        self.set_terminator(
            from,
            Terminator::Switch {
                scrutinee: default,
                arms: Box::new([(None, omitted)]),
                default: Some(join),
            },
        );
        if let Some(end) = self.lower_expr(default, omitted) {
            self.set_goto(end, join);
        }
        join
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
        let mut pending = vec![self.entry];
        while let Some(block) = pending.pop() {
            if reached.insert(block) {
                pending.extend(self.blocks[block].successors());
            }
        }
        for f in finallys {
            if reached.contains(&f.try_entry) && !reached.contains(&f.entry) {
                self.set_terminator(f.end, Terminator::Unreachable);
            }
        }
    }

    fn finish(mut self) -> Cfg<'db> {
        self.cut_uncompleted_finallys();
        let predecessors = compute_predecessors(&self.blocks);
        let dead_predecessors = compute_dead_predecessors(&self.blocks);

        // All arena bindings are tracked locals (parameters, `let`/`var`,
        // pattern, and catch bindings). The dense index is arena order.
        let locals: Vec<BindingId<'db>> = self.body.bindings.iter().map(|(id, _)| id).collect();
        let mut local_index = FxHashMap::default();
        for (i, b) in locals.iter().enumerate() {
            local_index.insert(*b, i);
        }

        // Parameter bindings are definitely assigned on entry.
        let mut params = Vec::new();
        for &pat in self.params.iter() {
            collect_pat_bindings(self.body, pat, &mut |b| {
                if let Some(&idx) = local_index.get(&b) {
                    params.push(idx);
                }
            });
        }
        // An accessor's `field` holds a value whenever the accessor runs.
        let field = self.body.backing_field.filter(|_| !self.lambda_body);
        params.extend(field.and_then(|b| local_index.get(&b).copied()));
        params.sort_unstable();
        params.dedup();

        Cfg {
            blocks: self.blocks,
            entry: self.entry,
            exit: self.exit,
            predecessors,
            dead_predecessors,
            expr_block_map: self.expr_block_map,
            expr_copy_blocks: self.expr_copy_blocks,
            locals: locals.into_boxed_slice(),
            local_index,
            params: params.into_boxed_slice(),
            declared_with_value: self.declared_with_value,
            switch_arm_blocks: self.switch_arm_blocks.into_boxed_slice(),
            switch_no_result: self.switch_no_result.into_boxed_slice(),
            nested: self.nested.into_boxed_slice(),
            lambda_body: self.lambda_body,
        }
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
                .local_named(expr, &p.segments[0])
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

    /// Route an abrupt exit through the `finally` blocks it leaves behind.
    ///
    /// `start` is the block the jump is leaving from; `from_depth` is the
    /// `finally_stack` depth of the jump's target (0 for `return`, the loop's
    /// `finally_depth` for `break`/`continue`). Lowers a fresh copy of each
    /// pending `finally` body in `finally_stack[from_depth..]`, innermost first,
    /// chaining their continuations, and returns the block reached after the last
    /// one — the caller wires that to the jump's real target. Returns `None` if a
    /// `finally` body itself diverges (control never reaches the target), or
    /// `Some(start)` unchanged when there is no pending `finally`.
    ///
    /// While a copy is lowered the `finally_stack` is truncated to `from_depth`
    /// so a nested jump inside a `finally` sees only the still-outer blocks and
    /// the copies do not recurse into themselves.
    fn route_through_finally(
        &mut self,
        start: BasicBlockId<'db>,
        from_depth: usize,
    ) -> Option<BasicBlockId<'db>> {
        if from_depth >= self.finally_stack.len() {
            return Some(start);
        }
        // Innermost-first: the frames above `from_depth`, deepest last in the
        // stack, run in reverse order.
        let frames: Vec<(ExprId<'db>, usize)> = self.finally_stack[from_depth..]
            .iter()
            .rev()
            .map(|f| (f.finally_expr, f.handler_depth))
            .collect();
        let saved = self.finally_stack.split_off(from_depth);
        let saved_handlers = self.handler_stack.clone();
        let mut cur = start;
        let mut diverged = false;
        for (fin, handler_depth) in frames {
            self.handler_stack.truncate(handler_depth);
            let entry = self.new_block();
            self.set_goto(cur, entry);
            match self.lower_expr(fin, entry) {
                Some(c) => cur = c,
                None => {
                    diverged = true;
                    break;
                }
            }
        }
        self.handler_stack = saved_handlers;
        self.finally_stack.extend(saved);
        if diverged { None } else { Some(cur) }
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
    /// entered more recently, per `seq`. A labeled `break` only ever matches a
    /// loop today; switch statements don't carry a label in the HIR.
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

    // ---- lowering ------------------------------------------------------

    /// Lower `expr` starting in `current`. Returns the continuation block, or
    /// `None` if control does not fall through. A Kotlin jump continues in its
    /// dead successor ([`Self::after_jump`]), so in a Kotlin graph there
    /// always is a continuation, dead when control doesn't fall through.
    fn lower_expr(
        &mut self,
        expr: ExprId<'db>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        match self.expr_block_map.entry(expr) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(current);
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                self.expr_copy_blocks.entry(expr).or_default().push(current);
            }
        }
        // Past the thread's recursion budget the expression is a leaf: control
        // flows through it, and lowering has already reported the limit for
        // the body it came from (REQ-9889).
        let Some(_depth) = vlie_common::depth::enter() else {
            self.emit(current, CfgOp::Expr(expr));
            return Some(current);
        };
        let node = self.body.exprs[expr].clone();
        match node {
            // ── leaves ──
            Expr::Missing
            | Expr::Literal(_)
            | Expr::This { .. }
            | Expr::Super { .. }
            | Expr::ClassLiteral(_)
            | Expr::ClassRef(ClassRefTarget::Type(_))
            | Expr::MethodRef { receiver: None, .. }
            | Expr::Foreign(_) => {
                self.emit(current, CfgOp::Expr(expr));
                Some(current)
            }
            // `local::method` evaluates its receiver where the reference
            // appears (JLS 15.13.3), so a local receiver is read there.
            Expr::MethodRef {
                receiver: Some(receiver),
                ..
            }
            | Expr::ClassRef(ClassRefTarget::Expr(receiver)) => {
                self.lower_unary_op(expr, receiver, current)
            }
            Expr::LocalRef(_) | Expr::Path(_) => {
                // A read of a local, or an opaque path (field / global).
                match self.local_of(expr) {
                    Some(binding) => self.emit(current, CfgOp::Read(binding, expr)),
                    None => self.emit(current, CfgOp::Expr(expr)),
                }
                Some(current)
            }

            // ── calls / construction ──
            Expr::Call {
                receiver,
                args,
                outer,
                method_name,
                ..
            } => {
                let mut cur = current;
                if let Some(o) = outer {
                    cur = self.lower_expr(o, cur)?;
                }
                if let Some(r) = receiver {
                    cur = self.lower_expr(r, cur)?;
                } else if self.kotlin.is_some()
                    && let Some(b) = self.scopes.local_named(expr, &method_name)
                {
                    // A Kotlin call `g(..)` with no receiver whose name is a
                    // local in scope calls that local's `invoke`, reading it
                    // before its arguments.
                    self.emit(cur, CfgOp::Read(b, expr));
                }
                cur = self.lower_seq(&args, cur)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            // A qualified creation, `outer.new Inner()`, evaluates its outer
            // instance before its arguments (JLS 15.9.4).
            Expr::New { args, outer, .. } | Expr::NewAnonymous { args, outer, .. } => {
                let cur = match outer {
                    Some(o) => self.lower_expr(o, current)?,
                    None => current,
                };
                let cur = self.lower_seq(&args, cur)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }

            // ── operand-evaluating expressions (sequential) ──
            Expr::FieldAccess { receiver, .. } => self.lower_unary_op(expr, receiver, current),
            Expr::Index { base, index } => {
                let cur = self.lower_expr(base, current)?;
                let cur = self.lower_expr(index, cur)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::Cast { expr: inner, .. } => {
                let cur = self.lower_expr(inner, current)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::NotNullAssert(inner)
            | Expr::SuspendPoint(inner)
            | Expr::Dynamic(inner)
            | Expr::Opaque { expr: inner, .. }
            | Expr::Spread(inner)
            | Expr::Annotated { expr: inner, .. } => self.lower_unary_op(expr, inner, current),
            Expr::UnaryOp { expr: inner, .. } => self.lower_unary_op(expr, inner, current),
            // The subject was evaluated before the branches.
            Expr::WhenIn { container, .. } => self.lower_unary_op(expr, container, current),
            Expr::TypeCheck {
                expr: inner,
                binding,
                pattern,
                ..
            } => {
                let cur = self.lower_expr(inner, current)?;
                // `x is T` / `x instanceof T p` binds `p` on the matching path;
                // model the binding as a write so it is definitely assigned when
                // used inside the narrowed branch. A record pattern binds each
                // of its components the same way.
                if let Some(b) = binding {
                    self.declare(cur, b, Some(expr));
                }
                if let Some(p) = pattern {
                    for b in self.pat_bindings(p) {
                        self.declare(cur, b, Some(expr));
                    }
                }
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::StringConcat(parts) => {
                let cur = self.lower_seq(&parts, current)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::ArrayNew {
                dimensions,
                initializer,
                ..
            } => {
                let children: Vec<ExprId<'db>> = dimensions
                    .iter()
                    .chain(initializer.iter())
                    .copied()
                    .collect();
                let cur = self.lower_seq(&children, current)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::ArrayInit { elements, .. } => {
                let cur = self.lower_seq(&elements, current)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }
            Expr::Synchronized { lock, body } => {
                let cur = self.lower_expr(lock, current)?;
                self.lower_expr(body, cur)
            }
            Expr::Yield { value } => {
                let cur = self.lower_expr(value, current)?;
                self.emit(cur, CfgOp::Expr(expr));
                // A `yield` inside a switch expression diverges to the switch's
                // join block; the arm does not complete normally past this point.
                let target = self.switch_join_stack.last_mut().map(|f| {
                    f.1 = true;
                    f.0
                });
                if let Some(join) = target {
                    self.set_goto(cur, join);
                    None
                } else {
                    Some(cur)
                }
            }

            // ── lambdas: a nested graph, reached from the point it appears ──
            Expr::Lambda { body, .. } => {
                self.emit(current, CfgOp::Expr(expr));
                let hir: &'a Body<'db> = self.body;
                let params: &'a [PatId<'db>] = match &hir.exprs[expr] {
                    Expr::Lambda { params, .. } => params,
                    _ => &[],
                };
                let mut inner = CfgBuilder::new(
                    self.body,
                    self.scopes,
                    self.constants,
                    self.expected_exhaustive,
                );
                inner.root = Some(body);
                inner.params = params;
                inner.lambda_body = true;
                inner.enclosing_lambda = Some(expr);
                inner.kotlin = self.kotlin.as_ref().map(|flow| KotlinFlow {
                    finallys: Vec::new(),
                    compound_assign_rebinds: flow.compound_assign_rebinds,
                });
                // A local declared outside keeps how its declaration assigned
                // it, so an assignment to an initialized one is told apart.
                inner.declared_with_value = self.declared_with_value.clone();
                inner.build();
                let index = self.nested.len() as u32;
                self.nested.push(NestedGraph {
                    lambda: expr,
                    graph: inner.finish(),
                });
                self.emit(current, CfgOp::Nested(index));
                Some(current)
            }

            // ── assignments ──
            // A local is written once its value is computed. An array element's
            // or field's operands are evaluated first, before the right-hand
            // side (JLS 15.26.1), as Kotlin's `a[i] = v`, `a.set(i, v)`, does.
            Expr::Assign { target, value } => match self.local_of(target) {
                Some(b) => {
                    let cur = self.lower_expr(value, current)?;
                    self.emit(cur, CfgOp::Write(b, expr));
                    Some(cur)
                }
                None => {
                    let cur = self.lower_expr(target, current)?;
                    self.lower_expr(value, cur)
                }
            },
            Expr::CompoundAssign { target, value, .. } => {
                let cur = self.lower_expr(target, current)?;
                let cur = self.lower_expr(value, cur)?;
                if let Some(b) = self.local_of(target)
                    && self
                        .kotlin
                        .as_ref()
                        .is_none_or(|flow| (flow.compound_assign_rebinds)(expr, b))
                {
                    self.emit(cur, CfgOp::Write(b, expr));
                }
                Some(cur)
            }
            Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => {
                if let Some(b) = self.local_of(target) {
                    self.emit(current, CfgOp::Read(b, target));
                    self.emit(current, CfgOp::Write(b, expr));
                    Some(current)
                } else {
                    self.lower_expr(target, current)
                }
            }

            // ── boolean operators: short-circuit lowering ──
            Expr::BinaryOp {
                op: BinaryOp::And | BinaryOp::Or,
                ..
            } => {
                let merge = self.new_block();
                self.lower_condition(current, expr, merge, merge);
                Some(merge)
            }
            Expr::BinaryOp { lhs, rhs, .. } => {
                let cur = self.lower_expr(lhs, current)?;
                let cur = self.lower_expr(rhs, cur)?;
                self.emit(cur, CfgOp::Expr(expr));
                Some(cur)
            }

            // ── Kotlin null-flow operators ──
            Expr::SafeCall { receiver, call } => {
                // `receiver?.call` — the call only runs when receiver is non-null.
                let cur = self.lower_expr(receiver, current)?;
                let call_blk = self.new_block();
                let skip_blk = self.new_block();
                self.set_terminator(
                    cur,
                    Terminator::Branch {
                        condition: receiver,
                        then_block: call_blk,
                        else_block: skip_blk,
                    },
                );
                let call_cont = self.lower_expr(call, call_blk);
                self.join(&[call_cont, Some(skip_blk)])
            }
            Expr::Elvis {
                expr: inner,
                fallback,
            } => {
                // `inner ?: fallback` — fallback only runs when inner is null.
                let cur = self.lower_expr(inner, current)?;
                let fb_blk = self.new_block();
                let skip_blk = self.new_block();
                self.set_terminator(
                    cur,
                    Terminator::Branch {
                        condition: inner,
                        then_block: skip_blk,
                        else_block: fb_blk,
                    },
                );
                let fb_cont = self.lower_expr(fallback, fb_blk);
                self.join(&[Some(skip_blk), fb_cont])
            }

            // ── structured control flow ──
            Expr::Block { stmts, tail, label } => match label {
                Some(l) => self.lower_labeled_block(l, &stmts, tail, current),
                None => self.lower_block(&stmts, tail, current),
            },
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => self.lower_if(expr, condition, then_branch, else_branch, current),
            Expr::Loop { body, step, label } => self.lower_loop(body, step, label, current),
            Expr::Assert { condition, message } => {
                Some(self.lower_assert(condition, message, current))
            }
            Expr::ForEach { source, .. } => self.lower_unary_op(expr, source, current),
            Expr::Match {
                scrutinee,
                arms,
                is_expression,
            } => self.lower_match(expr, scrutinee, &arms, is_expression, current),
            Expr::Try {
                body,
                catches,
                finally,
                resource,
            } => self.lower_try(
                &TryParts {
                    body,
                    catches: &catches,
                    finally,
                    closes_resource: resource.is_some(),
                },
                current,
            ),

            // ── jumps (diverging) ──
            Expr::Return { value, .. } => {
                let cur = match value {
                    Some(v) => self.lower_expr(v, current)?,
                    None => current,
                };
                let exit = self.exit;
                // A `return` leaves every enclosing `try`, so run all pending
                // `finally` blocks (innermost first) before reaching the exit.
                if let Some(after) = self.route_through_finally(cur, 0) {
                    self.set_terminator(after, Terminator::Return { exit });
                }
                self.after_jump(cur)
            }
            Expr::Throw(operand) => {
                let cur = self.lower_expr(operand, current)?;
                let target = self.handler_stack.last().copied().unwrap_or(self.exit);
                self.set_terminator(cur, Terminator::Throw { target });
                self.after_jump(cur)
            }
            Expr::Break { label, value } => {
                let cur = match value {
                    Some(v) => self.lower_expr(v, current)?,
                    None => current,
                };
                let (target, depth) = self.break_frame(label).unwrap_or((self.exit, 0));
                // Run the `finally` blocks between this `break` and its loop.
                if let Some(after) = self.route_through_finally(cur, depth) {
                    self.set_goto(after, target);
                }
                self.after_jump(cur)
            }
            Expr::Continue { label } => {
                let (target, depth) = self
                    .loop_frame(label)
                    .map(|f| (f.continue_target, f.finally_depth))
                    .unwrap_or((self.exit, 0));
                if let Some(after) = self.route_through_finally(current, depth) {
                    self.set_goto(after, target);
                }
                self.after_jump(current)
            }
        }
    }

    /// Lower a single sub-expression then attribute `outer` to the same block.
    fn lower_unary_op(
        &mut self,
        outer: ExprId<'db>,
        inner: ExprId<'db>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let cur = self.lower_expr(inner, current)?;
        self.emit(cur, CfgOp::Expr(outer));
        Some(cur)
    }

    /// Lower a slice of sub-expressions left to right, threading the
    /// continuation. Returns `None` as soon as one diverges.
    fn lower_seq(
        &mut self,
        exprs: &[ExprId<'db>],
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let mut cur = current;
        for &e in exprs {
            cur = self.lower_expr(e, cur)?;
        }
        Some(cur)
    }

    /// A labeled block (`outer: { … }`). `break outer` inside it jumps to the
    /// block's own break target rather than falling through to the function
    /// exit — see [`LabeledBlockFrame`]. Without this the jump landed on
    /// `exit`, which both stranded the statement *after* the block (a false
    /// `J20001`) and read as the body completing normally (a false `J20003`).
    fn lower_labeled_block(
        &mut self,
        label: LabelId,
        stmts: &[vlie_hir::StmtId<'db>],
        tail: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let break_target = self.new_block();
        self.labeled_block_stack.push(LabeledBlockFrame {
            label,
            break_target,
            finally_depth: self.finally_stack.len(),
        });
        let cont = self.lower_block(stmts, tail, current);
        self.labeled_block_stack.pop();
        if let Some(c) = cont {
            self.set_goto(c, break_target);
        }
        // `break_target` may be predecessor-less (nothing breaks to the label
        // and the body diverges), in which case code after it is correctly
        // unreachable — the same contract as `lower_loop`.
        Some(break_target)
    }

    /// The continuation of the jump that ends `jump`: in a Kotlin graph its
    /// dead successor, a fresh block nothing else reaches; in a Java graph
    /// none.
    fn after_jump(&mut self, jump: BasicBlockId<'db>) -> Option<BasicBlockId<'db>> {
        self.kotlin.as_ref()?;
        let dead = self.new_block();
        self.blocks[jump].dead_successor = Some(dead);
        Some(dead)
    }

    fn lower_block(
        &mut self,
        stmts: &[vlie_hir::StmtId<'db>],
        tail: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        // `cur == None` means control has diverged in a Java body. The next
        // statement (if any) is dead code; it is lowered into a fresh
        // predecessor-less block, allocated lazily so a divergence with
        // nothing after it leaves no orphan block, so reachability can still
        // flag it.
        let mut cur = Some(current);
        for &stmt in stmts {
            let block = cur.unwrap_or_else(|| self.new_block());
            cur = self.lower_stmt(stmt, block);
        }
        if let Some(t) = tail {
            let block = cur.unwrap_or_else(|| self.new_block());
            cur = self.lower_expr(t, block);
        }
        cur
    }

    fn lower_stmt(
        &mut self,
        stmt: vlie_hir::StmtId<'db>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        match self.body.stmts[stmt].clone() {
            Stmt::Expr(e) => self.lower_expr(e, current),
            Stmt::Let {
                pat,
                initializer,
                delegate,
                ..
            } => {
                // A `by`-delegated local (`val x by lazy { … }`) has no plain
                // initializer, but the delegate expression still runs and the
                // binding is definitely assigned once it does — evaluate it the
                // same way an initializer would be.
                let assigning_expr = initializer.or(delegate);
                let cur = match assigning_expr {
                    Some(init) => self.lower_expr(init, current)?,
                    None => current,
                };
                // A declaration *with* an initializer or delegate assigns its
                // binding(s); a bare `int x;` leaves them definitely unassigned.
                // An enhanced `for` variable is assigned by its loop, not by
                // its declaration, so javac checks a write to a `final` one
                // as one to a blank `final` (JLS 14.14.2, 16):
                // `var.might.already.be.assigned`.
                let loop_variable = initializer.is_some_and(|i| self.is_for_each_step(i));
                for b in self.pat_bindings(pat) {
                    if loop_variable {
                        self.emit(cur, CfgOp::Declare(b));
                        if let Some(v) = assigning_expr {
                            self.emit(cur, CfgOp::Write(b, v));
                        }
                    } else {
                        self.declare(cur, b, assigning_expr);
                    }
                }
                Some(cur)
            }
        }
    }

    fn lower_if(
        &mut self,
        outer: ExprId<'db>,
        condition: ExprId<'db>,
        then_branch: ExprId<'db>,
        else_branch: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let then_blk = self.new_block();
        let else_blk = self.new_block();
        // A constant condition folds away only for a loop's own synthetic
        // condition test, never for a source `if` — see
        // `Body::loop_condition_tests` and `lower_condition`.
        let fold = self.body.loop_condition_tests.contains(&outer);
        self.lower_condition_folding(current, condition, then_blk, else_blk, fold);
        let then_cont = self.lower_expr(then_branch, then_blk);
        let else_cont = match else_branch {
            Some(e) => self.lower_expr(e, else_blk),
            None => Some(else_blk),
        };
        self.join(&[then_cont, else_cont])
    }

    /// Lower a boolean `cond` so that `current` reaches `t` when it evaluates
    /// true and `f` when false, modeling `&&`/`||`/`!` short-circuiting.
    ///
    /// Folds a constant condition to its single taken edge — correct for every
    /// caller except a source `if`, which must use
    /// [`Self::lower_condition_folding`] with `fold = false`.
    fn lower_condition(
        &mut self,
        current: BasicBlockId<'db>,
        cond: ExprId<'db>,
        t: BasicBlockId<'db>,
        f: BasicBlockId<'db>,
    ) {
        self.lower_condition_folding(current, cond, t, f, true);
    }

    /// [`Self::lower_condition`], with control over constant folding. `fold`
    /// is `false` only for a source-level `if`: JLS §14.21 exempts the
    /// if-then(-else) statement from constant-condition reachability so that
    /// `if (DEBUG) { … }` compiles, while a loop's `while (true)` must fold
    /// for the statement after it to be unreachable.
    fn lower_condition_folding(
        &mut self,
        current: BasicBlockId<'db>,
        cond: ExprId<'db>,
        t: BasicBlockId<'db>,
        f: BasicBlockId<'db>,
        fold: bool,
    ) {
        // A bare boolean literal is constant in either language; Kotlin bodies
        // have no evaluator results, so it is all a Kotlin graph folds.
        let constant = match (self.constants.get(cond), &self.body.exprs[cond]) {
            (Some(vlie_types::constant::Constant::Boolean(v)), _) => Some(*v),
            (None, Expr::Literal(lit)) => match lit.kind {
                vlie_hir::LiteralKind::Bool(v) => Some(v),
                _ => None,
            },
            _ => None,
        };
        // A loop whose whole condition is a constant expression folds to its
        // taken edge (JLS 14.22): `while (true)` never completes normally, so
        // the statement after it is unreachable. Only the whole condition
        // counts, so `while (x || true)` keeps its exit. A source `if` passes
        // `fold = false` and keeps both edges, JLS 14.22's
        // conditional-compilation exception.
        if fold && let Some(value) = constant {
            if let Some(cur) = self.lower_expr(cond, current) {
                let (taken, untaken) = if value { (t, f) } else { (f, t) };
                self.set_goto(cur, taken);
                // The code after a Kotlin `while (true)` starts from the
                // state its condition leaves, as after a jump.
                if self.kotlin.is_some() {
                    self.blocks[cur].dead_successor = Some(untaken);
                }
            }
            return;
        }
        match self.body.exprs[cond].clone() {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::And,
            } => {
                let mid = self.new_block();
                self.lower_condition_folding(current, lhs, mid, f, false);
                self.lower_condition_folding(mid, rhs, t, f, false);
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Or,
            } => {
                let mid = self.new_block();
                self.lower_condition_folding(current, lhs, t, mid, false);
                self.lower_condition_folding(mid, rhs, t, f, false);
            }
            // `!c` is constant exactly when `c` is, so a loop test lowered as
            // `if (!cond) break` still folds its whole condition.
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Not,
            } => {
                self.lower_condition_folding(current, expr, f, t, fold);
            }
            // JLS 16.1.5: a boolean conditional `a ? b : c` splits its true and
            // false edges per branch so DA-when-true/false from `b` and `c`
            // propagate separately to `t` and `f`.
            Expr::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            } => {
                let tb = self.new_block();
                let eb = self.new_block();
                self.lower_condition_folding(current, condition, tb, eb, false);
                self.lower_condition_folding(tb, then_branch, t, f, false);
                self.lower_condition_folding(eb, else_branch, t, f, false);
            }
            _ => {
                // Evaluate the condition's reads/calls, then branch on it. A
                // constant condition's untaken edge stays reachable but
                // passes through a vacuous block, where every local is both
                // definitely assigned and definitely unassigned (JLS 16.1.1),
                // so `if (true) x = 1;` leaves `x` assigned.
                if let Some(cur) = self.lower_expr(cond, current) {
                    let (then_block, else_block) = match constant {
                        Some(true) => (t, self.vacuous_edge(f)),
                        Some(false) => (self.vacuous_edge(t), f),
                        None => (t, f),
                    };
                    self.set_terminator(
                        cur,
                        Terminator::Branch {
                            condition: cond,
                            then_block,
                            else_block,
                        },
                    );
                }
            }
        }
    }

    /// Lower a loop. A `continue` goes to its `step`, as the end of `body`
    /// does, and to the top of `body` when it has none (JLS 14.16).
    fn lower_loop(
        &mut self,
        body: ExprId<'db>,
        step: Option<ExprId<'db>>,
        label: Option<LabelId>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let header = self.new_block();
        self.set_goto(current, header);
        let step = step.map(|step| (step, self.new_block()));
        let next = step.map_or(header, |(_, block)| block);
        let break_target = self.new_block();
        let seq = self.alloc_break_seq();
        self.loop_stack.push(LoopFrame {
            label,
            continue_target: next,
            break_target,
            finally_depth: self.finally_stack.len(),
            seq,
        });
        if let Some(end) = self.lower_expr(body, header) {
            self.set_goto(end, next);
        }
        // Without a jump or a fall-through to it, the step is dead, as an
        // update list after a body that always returns is.
        if let Some((step, block)) = step
            && let Some(end) = self.lower_expr(step, block)
        {
            self.set_goto(end, header);
        }
        self.loop_stack.pop();
        // `break_target` may be predecessor-less (an infinite loop with no
        // break), in which case code after the loop is correctly unreachable.
        Some(break_target)
    }

    /// Lower `assert condition : message`. A run with assertions disabled
    /// evaluates neither, so what the condition assigns isn't definitely
    /// assigned after the statement (JLS 16.2.10).
    fn lower_assert(
        &mut self,
        condition: ExprId<'db>,
        message: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) -> BasicBlockId<'db> {
        let enabled = self.new_block();
        let failed = self.new_block();
        let after = self.new_block();
        self.set_terminator(
            current,
            Terminator::Switch {
                scrutinee: condition,
                arms: Box::new([(None, enabled)]),
                default: Some(after),
            },
        );
        self.lower_condition_folding(enabled, condition, after, failed, false);
        let thrown = match message {
            Some(message) => self.lower_expr(message, failed),
            None => Some(failed),
        };
        if let Some(end) = thrown {
            let target = self.handler_stack.last().copied().unwrap_or(self.exit);
            self.set_terminator(end, Terminator::Throw { target });
        }
        after
    }

    /// Java case constants and Kotlin condition expressions are ordinary
    /// reads. A colon group's fallthrough goes directly to the body and
    /// bypasses these tests.
    fn lower_pattern_exprs(
        &mut self,
        pat: PatId<'db>,
        mut block: BasicBlockId<'db>,
    ) -> BasicBlockId<'db> {
        let mut pending = SmallVec::<[_; 4]>::new();
        pending.push(pat);
        while let Some(pat) = pending.pop() {
            match &self.body.pats[pat] {
                Pat::Literal(expr) => {
                    block = self
                        .lower_expr(*expr, block)
                        .unwrap_or_else(|| self.new_block());
                }
                Pat::Or(parts) | Pat::Destructure { fields: parts, .. } => {
                    pending.extend(parts.iter().rev().copied());
                }
                Pat::Bind {
                    subpat: Some(inner),
                    ..
                } => pending.push(*inner),
                _ => {}
            }
        }
        block
    }

    /// Kotlin tests alternatives in order. A successful test skips the
    /// remaining alternatives, and a failed one carries its effects forward.
    fn lower_when_tests(
        &mut self,
        scrutinee: ExprId<'db>,
        pat: PatId<'db>,
        mut test: BasicBlockId<'db>,
        matched: BasicBlockId<'db>,
        fail: BasicBlockId<'db>,
    ) {
        let alternatives = match &self.body.pats[pat] {
            Pat::Or(parts) => parts.as_ref(),
            _ => std::slice::from_ref(&pat),
        };
        for (i, &part) in alternatives.iter().enumerate() {
            let end = self.lower_pattern_exprs(part, test);
            let next = if i + 1 == alternatives.len() {
                fail
            } else {
                self.new_block()
            };
            self.set_terminator(
                end,
                Terminator::Switch {
                    scrutinee,
                    arms: Box::new([(Some(part), matched)]),
                    default: (!self.pat_is_irrefutable(part)).then_some(next),
                },
            );
            test = next;
        }
    }

    fn lower_match(
        &mut self,
        outer: ExprId<'db>,
        scrutinee: ExprId<'db>,
        arms: &[vlie_hir::MatchArm<'db>],
        is_expression: bool,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let cur = self.lower_expr(scrutinee, current)?;
        // Only Java's switch expression takes its value from `yield`s, which
        // a Kotlin `when` in value position has none of.
        let yields = is_expression && self.kotlin.is_none();
        // JLS 16.2.9: locals declared directly inside a switch block start
        // definitely unassigned on every entry to the switch (including each
        // iteration of an enclosing loop), so a write in one `case` does not
        // leak around a loop back-edge into a mutually exclusive `case`.
        if self.kotlin.is_none() {
            for arm in arms {
                for b in self.block_declared_locals(arm.body) {
                    self.emit(cur, CfgOp::Unassign(b));
                }
            }
        }

        // A switch that must be exhaustive, or a wildcard / irrefutable
        // unguarded arm, leaves no fall-through default edge.
        let exhaustive = self.expected_exhaustive.contains(&outer)
            || arms
                .iter()
                .any(|a| a.guard.is_none() && self.pat_is_irrefutable(a.pat));
        let default_blk = if exhaustive {
            None
        } else {
            Some(self.new_block())
        };

        // Pre-allocate every arm's entry block so a failed guard can chain to the
        // *next* arm's pattern test — Java/Kotlin semantics: a guard failure does
        // not skip to the default, it falls through to the following case. Routing
        // it to the default/exit instead would make an exhaustive guarded switch
        // look as though it completes normally (a false MissingReturnStatement).
        let arm_entries: Vec<BasicBlockId<'db>> = arms.iter().map(|_| self.new_block()).collect();

        // A switch *expression* needs a join block up front so `yield` inside an
        // arm can diverge to it; the same block is the switch's value
        // continuation.
        let expr_join = if yields {
            let j = self.new_block();
            self.switch_join_stack.push((j, false));
            Some(j)
        } else {
            None
        };

        // A switch *statement* needs its own break target up front too — a bare
        // `break;` in an arm body must reach it rather than the innermost
        // enclosing loop (JLS: `break` exits the nearest loop *or* switch).
        // A Kotlin `when` is no `break` target: a `break` or `continue` in
        // it reaches the enclosing loop.
        let stmt_break_target = if is_expression || self.kotlin.is_some() {
            None
        } else {
            let target = self.new_block();
            let seq = self.alloc_break_seq();
            self.switch_break_stack.push(SwitchBreakFrame {
                target,
                finally_depth: self.finally_stack.len(),
                seq,
            });
            Some(target)
        };

        // Every arm's body block exists up front too, because a colon-form
        // group that completes normally continues into the next group's
        // body, past that group's pattern test and guard (JLS 14.11.3).
        let body_blks: Vec<BasicBlockId<'db>> = arms.iter().map(|_| self.new_block()).collect();

        let mut switch_arms: Vec<(Option<PatId<'db>>, BasicBlockId<'db>)> = Vec::new();
        let mut conts: Vec<Option<BasicBlockId<'db>>> = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            let test = arm_entries[i];
            let body_blk = body_blks[i];
            let fail = arm_entries
                .get(i + 1)
                .copied()
                .unwrap_or(default_blk.unwrap_or(self.exit));
            let arm_entry = if self.kotlin.is_some() {
                let matched = if arm.guard.is_some() {
                    self.new_block()
                } else {
                    body_blk
                };
                self.lower_when_tests(scrutinee, arm.pat, test, matched, fail);
                matched
            } else {
                switch_arms.push((Some(arm.pat), test));
                self.lower_pattern_exprs(arm.pat, test)
            };

            // A matched pattern binds its variables before a guard can read them.
            for b in self.pat_bindings(arm.pat) {
                self.declare(arm_entry, b, Some(arm.body));
            }

            if let Some(guard) = arm.guard {
                self.lower_condition(arm_entry, guard, body_blk, fail);
            } else if arm_entry != body_blk {
                self.set_goto(arm_entry, body_blk);
            }
            let cont = self.lower_expr(arm.body, body_blk);
            if arm.falls_through
                && let Some(next) = body_blks.get(i + 1)
            {
                if let Some(b) = cont {
                    self.set_goto(b, *next);
                }
                continue;
            }
            // In a switch *expression*, a block-bodied arm that can complete
            // normally reaches the arm end without `yield`ing — a
            // `SwitchExpressionCompletesNormally` error, which JLS 14.22
            // decides: a live continuation here isn't that judgement, as a
            // `finally` lowered after a body that never completes still
            // continues. A bare-expression arrow arm implicitly yields its
            // value, so only block bodies are candidates.
            if yields && matches!(self.body.exprs[arm.body], Expr::Block { .. }) {
                self.switch_arm_blocks.push((outer, arm.body));
            }
            conts.push(cont);
        }

        if let Some(d) = default_blk {
            conts.push(Some(d));
        }

        if self.kotlin.is_some()
            && let Some(&first) = arm_entries.first()
        {
            self.set_goto(cur, first);
        } else {
            self.set_terminator(
                cur,
                Terminator::Switch {
                    scrutinee,
                    arms: switch_arms.into_boxed_slice(),
                    default: default_blk,
                },
            );
        }

        if let Some(join) = expr_join {
            let yielded = self
                .switch_join_stack
                .pop()
                .map(|(_, u)| u)
                .unwrap_or(false);
            // Every arm's normal continuation converges on the join, alongside
            // any `yield` edges. If nothing reaches the join — no arm yields and
            // none completes normally (every arm throws/returns) — the switch
            // expression has no result and the join is unreachable.
            let mut has_pred = yielded;
            for b in conts.iter().flatten() {
                self.set_goto(*b, join);
                has_pred = true;
            }
            if has_pred {
                Some(join)
            } else {
                self.switch_no_result.push(outer);
                None
            }
        } else if let Some(target) = stmt_break_target {
            self.switch_break_stack.pop();
            // Every arm's normal fallthrough converges on the break target,
            // alongside any `break;` inside an arm body (wired directly to it
            // during body lowering). Unconditionally returning it — rather than
            // only when some `cont` is live, as `self.join(&conts)` used to do —
            // mirrors `lower_loop`'s `break_target`: if nothing reaches it (every
            // arm throws/returns and no arm breaks), it is correctly left
            // predecessor-less so the reachability pass can still flag it, and
            // code after the switch, as unreachable.
            for b in conts.iter().flatten() {
                self.set_goto(*b, target);
            }
            Some(target)
        } else {
            // A Kotlin `when` completes normally only through an arm that
            // does. When every arm jumps, the join is dead, and it meets the
            // states those jumps leave.
            self.join(&conts)
        }
    }

    fn lower_try(
        &mut self,
        parts: &TryParts<'_, 'db>,
        current: BasicBlockId<'db>,
    ) -> Option<BasicBlockId<'db>> {
        let TryParts {
            body,
            catches,
            finally,
            closes_resource,
        } = *parts;
        let has_finally = finally.is_some();
        let finally_normal = if has_finally {
            Some(self.new_block())
        } else {
            None
        };
        let finally_exc = if has_finally {
            Some(self.new_block())
        } else {
            None
        };

        // Pre-allocate catch entry blocks, and a dispatch block routing to all
        // of them: which clause's declared type actually matches an escaping
        // exception is a type-level question this CFG does not model, so
        // every clause must be reachable from a thrown exception, not just
        // the first — a real `Switch` (rather than a plain `Goto` to
        // `catch_blocks[0]`) keeps every later clause from reading as dead
        // code by construction.
        let catch_blocks: Vec<BasicBlockId<'db>> =
            catches.iter().map(|_| self.new_block()).collect();
        let catch_dispatch = if catch_blocks.is_empty() {
            None
        } else {
            let dispatch = self.new_block();
            self.set_terminator(
                dispatch,
                Terminator::Switch {
                    scrutinee: body,
                    arms: catch_blocks.iter().map(|&b| (None, b)).collect(),
                    default: None,
                },
            );
            Some(dispatch)
        };

        let outer_handler = self.handler_stack.last().copied().unwrap_or(self.exit);
        let handler = catch_dispatch.or(finally_exc).unwrap_or(outer_handler);

        // The block control reaches after the protected region completes
        // normally: the normal-path `finally` copy, else straight to the join.
        let mut conts: Vec<Option<BasicBlockId<'db>>> = Vec::new();

        // While the body and catch clauses are lowered, an abrupt exit
        // (`break`/`continue`/`return`) leaving this `try` must run its
        // `finally`. Push the frame so those jumps route through a fresh copy.
        if let Some(f) = finally {
            self.finally_stack.push(FinallyFrame {
                finally_expr: f,
                handler_depth: self.handler_stack.len(),
            });
        }

        // Every block made while the handler is pushed reaches it. The empty
        // entry block's edge carries the state before the `try`, which is
        // where a handler starts (JLS 16.2.15), whatever the body contains.
        self.handler_stack.push(handler);
        let try_entry = self.new_block();
        let body_start = self.new_block();
        self.set_goto(current, try_entry);
        self.set_goto(try_entry, body_start);
        let body_cont = self.lower_expr(body, body_start);
        self.handler_stack.pop();
        let normal_after = finally_normal;
        if let Some(b) = body_cont {
            match normal_after {
                Some(fin) => self.set_goto(b, fin),
                None => conts.push(Some(b)),
            }
        }

        // Catch bodies run outside their own try's catch clauses: an exception
        // thrown in one runs the `finally`, when there is one, and then
        // propagates to the enclosing handler (JLS 14.20.2).
        if let Some(fin_exc) = finally_exc {
            self.handler_stack.push(fin_exc);
        }
        for (i, clause) in catches.iter().enumerate() {
            let cb = catch_blocks[i];
            self.declare(cb, clause.binding, Some(clause.body));
            // The clause body starts in a block made under that handler, so
            // its first statements reach the `finally` too.
            let start = if finally_exc.is_some() {
                let start = self.new_block();
                self.set_goto(cb, start);
                start
            } else {
                cb
            };
            let cont = self.lower_expr(clause.body, start);
            if let Some(b) = cont {
                match normal_after {
                    Some(fin) => self.set_goto(b, fin),
                    None => conts.push(Some(b)),
                }
            }
        }
        if finally_exc.is_some() {
            self.handler_stack.pop();
        }

        // The body and catch clauses are lowered; their abrupt exits have taken
        // their own `finally` copies. Pop the frame before lowering the
        // normal-/exceptional-path copies below.
        if has_finally {
            self.finally_stack.pop();
        }

        if let Some(fin_entry) = finally_normal {
            let f = finally.expect("invariant: finally_normal is Some only when finally is Some");
            let cont = self.lower_expr(f, fin_entry);
            if let (Some(flow), Some(end)) = (&mut self.kotlin, cont) {
                flow.finallys.push(NormalFinally {
                    try_entry,
                    entry: fin_entry,
                    end,
                });
            }
            conts.push(cont);
        }
        if let Some(fin_entry) = finally_exc {
            let f = finally.expect("invariant: finally_exc is Some only when finally is Some");
            // After the exceptional-path finally, re-raise to the enclosing
            // handler / exit. What closing a resource throws here is
            // suppressed, so it goes on to the same re-raise.
            let raise = closes_resource.then(|| self.new_block());
            self.handler_stack.extend(raise);
            let end = self.lower_expr(f, fin_entry);
            if raise.is_some() {
                self.handler_stack.pop();
            }
            if let (Some(raise), Some(end)) = (raise, end) {
                self.set_goto(end, raise);
            }
            if let Some(from) = raise.or(end) {
                self.set_terminator(
                    from,
                    Terminator::Throw {
                        target: outer_handler,
                    },
                );
            }
        }

        self.join(&conts)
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
