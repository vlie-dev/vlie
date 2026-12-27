// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a Java statement can complete normally, and which statements are
//! unreachable (JLS 14.22).
//!
//! The rules read only statement structure, `break` and `continue` targets
//! and constant expressions, so they run over HIR with the constant
//! evaluator and need neither types nor a flow graph. Name resolution needs
//! the answer, because a pattern variable is in scope after an `if` or a
//! loop only when 14.22 says so (JLS 6.3.2, ADR-0412), and resolution sits
//! below the flow graph, so the judgement lives here.
//!
//! It never reads [`crate::constant::body_constants`]: that query resolves
//! every name of the body, and resolving a name can ask this module, so it
//! evaluates the few loop conditions it needs on demand.

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::{
    BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, IntroductionRule, LabelId,
    MatchArm, Pat, PatId, PatternIntroduction, ScopeIdx, Stmt, StmtId, each_child,
};
use vlie_salsa::Db;
use vlie_types::constant::Constant;

use crate::constant::OnDemandConstants;
use crate::import_map::FileImportMap;

/// How a statement completes, assuming it is reachable (JLS 14.22).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Completion {
    /// The statement can complete normally.
    pub can_complete_normally: bool,
    /// A reachable `break` exits the statement with the statement as its
    /// target, which JLS 6.3.2.3 to 6.3.2.7 read for loops and labeled
    /// statements.
    pub breaks_to_itself: bool,
}

/// How the statement `stmt` of the Java body `bwsm` completes, taking it as
/// reachable (JLS 14.22). `stmt` is a statement-shaped expression: a block,
/// an `if`, a loop, a `switch`, a `try`, a jump, or an expression statement,
/// which completes normally.
pub fn completion<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    stmt: ExprId<'db>,
) -> Completion {
    completion_with(Walker::new(db, fim, func, bwsm), stmt)
}

/// [`completion`] of `stmt` by `walker`, which carries what the walk reads.
fn completion_with<'db>(mut walker: Walker<'_, 'db>, stmt: ExprId<'db>) -> Completion {
    let can_complete_normally = walker.expr(stmt);
    Completion {
        can_complete_normally,
        breaks_to_itself: walker.broken.contains(&stmt),
    }
}

/// Whether the statement `stmt` of the Java body `bwsm` can complete
/// normally, taking it as reachable (JLS 14.22).
pub fn can_complete_normally<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    stmt: ExprId<'db>,
) -> bool {
    completion(db, fim, func, bwsm, stmt).can_complete_normally
}

/// Whether the statement a `Pattern` scope follows introduces the scope's
/// bindings into the rest of its block, by its JLS 6.3.2 rule: an `if`
/// whose abrupt branch can't complete normally and whose other branch can, a
/// loop no reachable `break` leaves, and neither left by a reachable `break`
/// to a label wrapping it.
///
/// `exhaustive` is the set [`body_walks`] reads. A caller above inference
/// passes it; name resolution, which sits below, passes `None` and reads the
/// labels alone.
pub fn introduction_in_force<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    introduction: &PatternIntroduction<'db>,
    exhaustive: Option<&FxHashSet<ExprId<'db>>>,
) -> bool {
    let completion = |stmt| {
        let mut walker = Walker::new(db, fim, func, bwsm);
        walker.exhaustive = exhaustive;
        completion_with(walker, stmt)
    };
    let rule = match introduction.rule {
        IntroductionRule::If { abrupt, normal } => {
            !completion(abrupt).can_complete_normally
                && normal.is_none_or(|n| completion(n).can_complete_normally)
        }
        IntroductionRule::Loop(loop_expr) => !completion(loop_expr).breaks_to_itself,
    };
    rule && introduction
        .labeled
        .iter()
        .all(|&labeled| !completion(labeled).breaks_to_itself)
}

/// The scope tree of `bwsm` as name resolution reads it: each `Pattern`
/// scope whose statement doesn't introduce its bindings into the rest of the
/// block is emptied. For a consumer that walks the scope tree itself, such
/// as flow analysis, so it finds the binding [`crate::resolve_name_in_body`]
/// does. Borrows the tree when no scope is out of force.
pub fn scopes_in_force<'a, 'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
) -> Cow<'a, BodyScopes<'db>> {
    let out_of_force: Vec<ScopeIdx<'db>> = bwsm
        .scopes
        .iter()
        .filter(|(_, data)| {
            data.introduced_by
                .as_ref()
                .is_some_and(|i| !introduction_in_force(db, fim, func, bwsm, i, None))
        })
        .map(|(idx, _)| idx)
        .collect();
    if out_of_force.is_empty() {
        return Cow::Borrowed(&bwsm.scopes);
    }
    Cow::Owned(
        bwsm.scopes
            .without_bindings_of(&out_of_force, &bwsm.body.bindings),
    )
}

/// The reachability of a whole Java body's statements (JLS 14.22): whether
/// its block can complete normally, and the first unreachable statement of
/// each run of them, in the order the walk meets them. The walk doesn't
/// enter expressions, so a lambda's body and a switch expression arm's body
/// are walked from roots of their own (see [`statement_roots`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyReachability<'db> {
    /// The root can complete normally, so control can reach its end.
    pub can_complete_normally: bool,
    /// Each statement 14.22 makes unreachable that follows a reachable one
    /// or begins a contained statement no reachable path enters.
    pub unreachable: Vec<StmtId<'db>>,
    /// Each statement the walk reached, in the order it met them.
    pub reachable: Vec<StmtId<'db>>,
    /// The body of each colon-form group of a switch statement that the
    /// group before it, holding statements, can complete normally into, in
    /// the order the walk met them. Unreachable statements are walked for
    /// these too, as javac's `Flow.AliveAnalyzer.visitSwitch` starts every
    /// case alive whatever precedes the switch.
    pub fall_throughs: Vec<ExprId<'db>>,
    /// The body of each colon-form group of a switch statement that can
    /// complete normally into the group after it, empty or not, walked as
    /// [`Self::fall_throughs`] is. javac reads this as the group's
    /// `completesNormally` when it checks a pattern a group falls into.
    pub completing_groups: Vec<ExprId<'db>>,
    /// The block of each `finally` that can't complete normally, in the
    /// order the walk met them, unreachable ones included, as javac's
    /// `Flow.AliveAnalyzer.visitTry` warns `finally.cannot.complete` for
    /// each.
    pub abrupt_finallies: Vec<ExprId<'db>>,
}

/// The reachability of the statements of the Java body `bwsm` (JLS 14.22),
/// with `exhaustive` as [`body_walks`] reads it.
pub fn body_reachability<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    exhaustive: &FxHashSet<ExprId<'db>>,
) -> BodyReachability<'db> {
    match bwsm.body.body_expr {
        Some(root) => Roots {
            db,
            fim,
            func,
            bwsm,
            exhaustive,
        }
        .walk(StatementRoot::Block(root)),
        None => BodyReachability::of_no_block(),
    }
}

/// The 14.22 walks of the Java body `bwsm`: its block's, and the walk from
/// each root [`statement_roots`] names, which a lambda's body and a switch
/// expression arm's body are because the walk over statements doesn't enter
/// expressions.
///
/// `exhaustive` holds the switch statements inference found enhanced by
/// their selector's type (JLS 14.11.2), which can't complete normally by
/// matching no label. This crate sits below inference, so it sees only the
/// labels; without the set, a switch over a sealed interface whose labels
/// are all qualified enum constants reads as one that can.
pub fn body_walks<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    exhaustive: &FxHashSet<ExprId<'db>>,
) -> BodyWalks<'db> {
    let walker = Roots {
        db,
        fim,
        func,
        bwsm,
        exhaustive,
    };
    let body = match bwsm.body.body_expr {
        Some(root) => walker.walk(StatementRoot::Block(root)),
        None => BodyReachability::of_no_block(),
    };
    let roots: Vec<_> = statement_roots(bwsm)
        .into_iter()
        .map(|root| (root, walker.walk(root)))
        .collect();
    let by_root = roots
        .iter()
        .enumerate()
        .map(|(index, (root, _))| (root.body(), index))
        .collect();
    BodyWalks {
        body,
        roots,
        by_root,
    }
}

/// The walks [`body_walks`] answers for one body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyWalks<'db> {
    /// The walk of the body's block.
    pub body: BodyReachability<'db>,
    /// The walk from each root [`statement_roots`] names, in its order.
    pub roots: Vec<(StatementRoot<'db>, BodyReachability<'db>)>,
    /// The index into `roots` of each root's statement.
    by_root: FxHashMap<ExprId<'db>, usize>,
}

impl<'db> BodyWalks<'db> {
    /// The block's walk, then each root's.
    pub fn all(&self) -> impl Iterator<Item = &BodyReachability<'db>> + '_ {
        std::iter::once(&self.body).chain(self.roots.iter().map(|(_, walk)| walk))
    }

    /// The walk from the root whose statement is `body`: a lambda's body or
    /// a switch expression arm's body.
    pub fn of_root(&self, body: ExprId<'db>) -> Option<&BodyReachability<'db>> {
        self.by_root.get(&body).map(|&index| &self.roots[index].1)
    }
}

impl BodyReachability<'_> {
    /// The reachability of a body with no block, which completes normally.
    fn of_no_block() -> Self {
        Self {
            can_complete_normally: true,
            unreachable: Vec::new(),
            reachable: Vec::new(),
            fall_throughs: Vec::new(),
            completing_groups: Vec::new(),
            abrupt_finallies: Vec::new(),
        }
    }
}

/// What every walk of one body reads.
#[derive(Copy, Clone)]
struct Roots<'a, 'db> {
    db: &'db dyn Db,
    fim: &'a FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    exhaustive: &'a FxHashSet<ExprId<'db>>,
}

impl<'a, 'db> Roots<'a, 'db> {
    /// The reachability of the statements under `root`, taken as reachable.
    fn walk(self, root: StatementRoot<'db>) -> BodyReachability<'db> {
        let mut walker = Walker::new(self.db, self.fim, self.func, self.bwsm);
        walker.exhaustive = Some(self.exhaustive);
        walker.walk_dead_code = true;
        walker.yield_completes = matches!(root, StatementRoot::Block(_));
        let can_complete_normally = walker.expr(root.body());
        BodyReachability {
            can_complete_normally,
            unreachable: walker.unreachable,
            reachable: walker.reachable,
            fall_throughs: walker.fall_throughs,
            completing_groups: walker.completing_groups,
            abrupt_finallies: walker.abrupt_finallies,
        }
    }
}

/// A statement whose statements 14.22 judges on their own, because the walk
/// over statements doesn't enter expressions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StatementRoot<'db> {
    /// The body's block or a lambda's body. It is in no switch expression,
    /// so a `yield` in it, misplaced or below release 14 the call
    /// `yield(…)`, completes normally.
    Block(ExprId<'db>),
    /// A switch expression arm's body, which a `yield` leaves.
    SwitchArm(ExprId<'db>),
}

impl<'db> StatementRoot<'db> {
    /// The statement the walk starts from.
    pub fn body(self) -> ExprId<'db> {
        match self {
            Self::Block(body) | Self::SwitchArm(body) => body,
        }
    }
}

/// The roots whose statements 14.22 judges apart from the body's block,
/// because the walk over statements doesn't enter expressions: each lambda's
/// body and each switch expression arm's body, in arena order.
pub fn statement_roots<'db>(bwsm: &BodyWithSourceMap<'db>) -> Vec<StatementRoot<'db>> {
    let mut roots = Vec::new();
    for (_, expr) in bwsm.body.exprs.iter() {
        match expr {
            Expr::Lambda { body, .. } => roots.push(StatementRoot::Block(*body)),
            Expr::Match {
                arms,
                is_expression: true,
                ..
            } => roots.extend(arms.iter().map(|a| StatementRoot::SwitchArm(a.body))),
            _ => {}
        }
    }
    roots
}

/// What a `break` or `continue` can name as its target.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TargetKind {
    Loop,
    Switch,
    Labeled,
}

#[derive(Copy, Clone, Debug)]
struct Target<'db> {
    expr: ExprId<'db>,
    kind: TargetKind,
    label: Option<LabelId>,
}

struct Walker<'a, 'db> {
    db: &'db dyn Db,
    fim: &'a FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    /// The evaluator of the loop conditions the walk meets, made on the
    /// first, which keeps each condition's value for the walks of dead
    /// statements it hands the evaluator to.
    constants: Option<OnDemandConstants<'a, 'db>>,
    /// The statements enclosing the current one that a jump can target,
    /// innermost last.
    targets: Vec<Target<'db>>,
    /// The targets of the reachable `break`s that exit their statement.
    broken: FxHashSet<ExprId<'db>>,
    /// The loops a reachable `continue` continues.
    continued: FxHashSet<ExprId<'db>>,
    unreachable: Vec<StmtId<'db>>,
    reachable: Vec<StmtId<'db>>,
    /// See [`body_walks`]; `None` where the caller has no types.
    exhaustive: Option<&'a FxHashSet<ExprId<'db>>>,
    /// See [`BodyReachability::fall_throughs`].
    fall_throughs: Vec<ExprId<'db>>,
    /// See [`BodyReachability::completing_groups`].
    completing_groups: Vec<ExprId<'db>>,
    /// See [`BodyReachability::abrupt_finallies`].
    abrupt_finallies: Vec<ExprId<'db>>,
    /// Whether statements no path reaches are walked too, for the switch
    /// groups they fall through; only a whole-body walk wants them.
    walk_dead_code: bool,
    /// Whether a `yield` completes normally, because the walk's root is a
    /// [`StatementRoot::Block`], in no switch expression. A walk from a
    /// single statement can't tell, so it takes a `yield` as leaving one.
    yield_completes: bool,
}

impl<'a, 'db> Walker<'a, 'db> {
    fn new(
        db: &'db dyn Db,
        fim: &'a FileImportMap<'db>,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
    ) -> Self {
        Self {
            db,
            fim,
            func,
            bwsm,
            constants: None,
            targets: Vec::new(),
            broken: FxHashSet::default(),
            continued: FxHashSet::default(),
            unreachable: Vec::new(),
            reachable: Vec::new(),
            exhaustive: None,
            fall_throughs: Vec::new(),
            completing_groups: Vec::new(),
            abrupt_finallies: Vec::new(),
            walk_dead_code: false,
            yield_completes: false,
        }
    }

    fn constant(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        let (db, func, bwsm, fim) = (self.db, self.func, self.bwsm, self.fim);
        self.constants
            .get_or_insert_with(|| OnDemandConstants::new(db, func, bwsm, fim))
            .eval(expr)
    }

    fn stmt(&mut self, stmt: StmtId<'db>) -> bool {
        self.reachable.push(stmt);
        self.jumps_out_of_switch_expressions(HirNode::Stmt(stmt));
        match &self.bwsm.body.stmts[stmt] {
            // A local variable declaration completes normally whatever its
            // initializer does.
            Stmt::Let { .. } => true,
            Stmt::Expr(expr) => self.expr(*expr),
        }
    }

    /// Walks the statements of a block in order, each reachable only when
    /// the one before it can complete normally, and answers whether the last
    /// can.
    fn sequence(&mut self, stmts: &[StmtId<'db>]) -> bool {
        for (i, &stmt) in stmts.iter().enumerate() {
            if !self.stmt(stmt) {
                if let Some(&next) = stmts.get(i + 1) {
                    self.unreachable.push(next);
                }
                self.walk_dead(&stmts[i + 1..]);
                return false;
            }
        }
        true
    }

    /// Walks statements no path reaches for the switch groups they fall
    /// through, as javac's `Flow.AliveAnalyzer` goes on scanning past an
    /// unreachable statement, and drops every other finding: the
    /// statements' jumps and unreachable statements belong to no reachable
    /// path.
    fn walk_dead(&mut self, stmts: &[StmtId<'db>]) {
        if !self.walk_dead_code || stmts.is_empty() {
            return;
        }
        let mut dead = Walker::new(self.db, self.fim, self.func, self.bwsm);
        dead.exhaustive = self.exhaustive;
        dead.targets = self.targets.clone();
        dead.yield_completes = self.yield_completes;
        dead.walk_dead_code = true;
        dead.constants = self.constants.take();
        for &stmt in stmts {
            dead.stmt(stmt);
        }
        self.constants = dead.constants.take();
        self.fall_throughs.extend(dead.fall_throughs);
        self.completing_groups.extend(dead.completing_groups);
        self.abrupt_finallies.extend(dead.abrupt_finallies);
    }

    /// Records the `break`s and `continue`s that leave a switch expression
    /// among the expressions `stmt` evaluates itself for the statements
    /// enclosing `stmt` that they name. No legal jump leaves a switch
    /// expression, but javac still lets an erroneous one leave its target
    /// when it analyzes flow past the error, so a loop such a `break` names
    /// can complete normally and the statement after it stays reachable
    /// (REQ-5352).
    fn jumps_out_of_switch_expressions(&mut self, stmt: HirNode<'db>) {
        let body = &self.bwsm.body;
        let mut switches = Vec::new();
        let mut work = Vec::new();
        each_child(body, stmt, |child| work.push(child));
        while let Some(node) = work.pop() {
            let HirNode::Expr(expr) = node else {
                continue;
            };
            match &body.exprs[expr] {
                Expr::Match {
                    is_expression: true,
                    ..
                } => switches.push(expr),
                // The walk enters these on its own, with their targets, and
                // walks a lambda's body from a root of its own.
                Expr::Block { .. }
                | Expr::If { .. }
                | Expr::Loop { .. }
                | Expr::Try { .. }
                | Expr::Match { .. }
                | Expr::Synchronized { .. }
                | Expr::Lambda { .. } => {}
                _ => each_child(body, node, |child| work.push(child)),
            }
        }
        for switch in switches {
            let Expr::Match { arms, .. } = &body.exprs[switch] else {
                continue;
            };
            for arm in arms.iter() {
                let mut arm_walk = Walker::new(self.db, self.fim, self.func, self.bwsm);
                arm_walk.exhaustive = self.exhaustive;
                arm_walk.targets = self.targets.clone();
                arm_walk.expr(arm.body);
                let enclosing = |t: &ExprId<'db>| self.targets.iter().any(|e| e.expr == *t);
                let broken: Vec<ExprId<'db>> =
                    arm_walk.broken.iter().copied().filter(enclosing).collect();
                let continued: Vec<ExprId<'db>> = arm_walk
                    .continued
                    .iter()
                    .copied()
                    .filter(enclosing)
                    .collect();
                self.broken.extend(broken);
                self.continued.extend(continued);
            }
        }
    }

    fn with_target<T>(&mut self, target: Target<'db>, walk: impl FnOnce(&mut Self) -> T) -> T {
        self.targets.push(target);
        let result = walk(self);
        self.targets.pop();
        result
    }

    fn break_target(&self, label: Option<LabelId>) -> Option<ExprId<'db>> {
        self.targets
            .iter()
            .rev()
            .find(|t| match label {
                Some(label) => t.label == Some(label),
                None => matches!(t.kind, TargetKind::Loop | TargetKind::Switch),
            })
            .map(|t| t.expr)
    }

    fn continue_target(&self, label: Option<LabelId>) -> Option<ExprId<'db>> {
        self.targets
            .iter()
            .rev()
            .find(|t| t.kind == TargetKind::Loop && label.is_none_or(|l| t.label == Some(l)))
            .map(|t| t.expr)
    }

    /// Whether the statement `expr` can complete normally, recording the
    /// jumps it makes reachably.
    fn expr(&mut self, expr: ExprId<'db>) -> bool {
        let body = &self.bwsm.body;
        match &body.exprs[expr] {
            Expr::Block { stmts, label, .. } => {
                let stmts = stmts.clone();
                match label {
                    Some(label) => {
                        let target = Target {
                            expr,
                            kind: TargetKind::Labeled,
                            label: Some(*label),
                        };
                        let normal = self.with_target(target, |w| w.sequence(&stmts));
                        normal || self.broken.contains(&expr)
                    }
                    None => self.sequence(&stmts),
                }
            }
            // `if` is the one statement whose condition never decides
            // reachability, so `if (false)` can guard code (JLS 14.22).
            Expr::If {
                then_branch,
                else_branch,
                ..
            } => {
                let (then_branch, else_branch) = (*then_branch, *else_branch);
                let then_normal = self.expr(then_branch);
                match else_branch {
                    Some(else_branch) => {
                        let else_normal = self.expr(else_branch);
                        then_normal || else_normal
                    }
                    None => true,
                }
            }
            Expr::Loop {
                body: loop_body,
                step,
                label,
            } => {
                let (loop_body, step, label) = (*loop_body, *step, *label);
                let target = Target {
                    expr,
                    kind: TargetKind::Loop,
                    label,
                };
                self.with_target(target, |w| w.loop_completes(expr, loop_body, step))
            }
            Expr::Break { label, .. } => {
                if let Some(target) = self.break_target(*label) {
                    self.broken.insert(target);
                }
                false
            }
            Expr::Continue { label } => {
                if let Some(target) = self.continue_target(*label) {
                    self.continued.insert(target);
                }
                false
            }
            Expr::Return { .. } | Expr::Throw(_) => false,
            // A `yield` leaves the switch expression it is in. Walked from the
            // body's block or a lambda's, it is in none, so it is misplaced or,
            // below release 14, the call `yield(…)`, which completes normally.
            Expr::Yield { .. } => self.yield_completes,
            Expr::Synchronized { body: inner, .. } => {
                let inner = *inner;
                self.expr(inner)
            }
            Expr::Try {
                body: try_body,
                catches,
                finally,
                ..
            } => {
                let (try_body, finally) = (*try_body, *finally);
                let catch_bodies: Vec<ExprId<'db>> = catches.iter().map(|c| c.body).collect();
                self.try_completes(try_body, &catch_bodies, finally)
            }
            Expr::Match {
                arms,
                is_expression: false,
                ..
            } => {
                let arms = arms.clone();
                let target = Target {
                    expr,
                    kind: TargetKind::Switch,
                    label: None,
                };
                self.with_target(target, |w| w.switch_completes(expr, &arms))
            }
            // Every other expression is an expression statement, which
            // completes normally.
            _ => true,
        }
    }

    /// A `while`, basic `for`, enhanced `for` or `do`, desugared to
    /// `loop { if (!cond) break; … }`, with the condition test in the loop's
    /// step for a `do` and missing for a `for` with no condition.
    fn loop_completes(
        &mut self,
        loop_expr: ExprId<'db>,
        loop_body: ExprId<'db>,
        step: Option<ExprId<'db>>,
    ) -> bool {
        let body = &self.bwsm.body;
        let is_test = |expr: &ExprId<'db>| body.loop_condition_tests.contains(expr);
        let do_test = step.filter(is_test);
        let stmts: Box<[StmtId<'db>]> = match &body.exprs[loop_body] {
            Expr::Block { stmts, .. } if do_test.is_none() => stmts.clone(),
            _ => Box::default(),
        };
        let test = do_test.or_else(|| match &body.stmts[*stmts.first()?] {
            Stmt::Expr(e) => Some(*e).filter(is_test),
            _ => None,
        });
        let condition = test.and_then(|t| match &body.exprs[t] {
            Expr::If { condition, .. } => match &body.exprs[*condition] {
                Expr::UnaryOp { expr, .. } => Some(*expr),
                _ => None,
            },
            _ => None,
        });
        let constant = condition.and_then(|c| match self.constant(c) {
            Some(Constant::Boolean(value)) => Some(value),
            _ => None,
        });
        let test_reachable = if do_test.is_some() {
            self.expr(loop_body) || self.continued.contains(&loop_expr)
        } else {
            let contained = &stmts[usize::from(test.is_some())..];
            // The contained statement is reachable unless the condition is
            // the constant `false`.
            if constant == Some(false) {
                self.unreachable.extend(contained.first().copied());
                self.walk_dead(contained);
            } else {
                self.sequence(contained);
            }
            true
        };
        // A loop with no condition, or the constant `true`, leaves only by a
        // `break`.
        let exits_by_condition = test.is_some() && test_reachable && constant != Some(true);
        exits_by_condition || self.broken.contains(&loop_expr)
    }

    /// A `try` completes normally when its block or a `catch` does and its
    /// `finally`, if any, does; a jump out of the block or a `catch` counts
    /// only when the `finally` can complete normally (JLS 14.22).
    fn try_completes(
        &mut self,
        try_body: ExprId<'db>,
        catches: &[ExprId<'db>],
        finally: Option<ExprId<'db>>,
    ) -> bool {
        let outer_broken = std::mem::take(&mut self.broken);
        let outer_continued = std::mem::take(&mut self.continued);
        let mut normal = self.expr(try_body);
        for &catch in catches {
            normal |= self.expr(catch);
        }
        let guarded_broken = std::mem::replace(&mut self.broken, outer_broken);
        let guarded_continued = std::mem::replace(&mut self.continued, outer_continued);
        let finally_normal = finally.is_none_or(|f| self.expr(f));
        if let Some(f) = finally
            && !finally_normal
        {
            self.abrupt_finallies.push(f);
        }
        if finally_normal {
            self.broken.extend(guarded_broken);
            self.continued.extend(guarded_continued);
        }
        normal && finally_normal
    }

    /// A `switch` statement completes normally when it has no arms, an arm
    /// can complete normally, a reachable `break` leaves it, or it is an
    /// old-style switch with no `default` label (JLS 14.22). A switch with a
    /// pattern or `null` label is enhanced, and must be exhaustive, so it
    /// can't complete by missing every label.
    ///
    /// Every arm's body is reachable, because its first statement bears a
    /// label (JLS 14.22). A colon-form group that can complete normally
    /// continues into the next group's statements, so only the last group's
    /// completion completes the switch; one that holds statements and does is
    /// recorded in [`Self::fall_throughs`], as javac's
    /// `Flow.AliveAnalyzer.visitSwitch` warns at the next case.
    fn switch_completes(&mut self, switch: ExprId<'db>, arms: &[MatchArm<'db>]) -> bool {
        let mut normal = arms.is_empty();
        let mut has_default = false;
        let mut enhanced = self.exhaustive.is_some_and(|e| e.contains(&switch));
        for (i, arm) in arms.iter().enumerate() {
            let (default, pattern) = self.label_kind(arm.pat);
            has_default |= default;
            enhanced |= pattern;
            let completes = self.expr(arm.body);
            match arms.get(i + 1) {
                Some(next) if arm.falls_through => {
                    if completes {
                        self.completing_groups.push(arm.body);
                    }
                    let has_statements = matches!(
                        &self.bwsm.body.exprs[arm.body],
                        Expr::Block { stmts, .. } if !stmts.is_empty()
                    );
                    if completes && has_statements {
                        self.fall_throughs.push(next.body);
                    }
                }
                _ => normal |= completes,
            }
        }
        normal || self.broken.contains(&switch) || (!has_default && !enhanced)
    }

    /// Whether the case label `pat` holds `default`, and whether it holds a
    /// pattern or `null`, which make the switch enhanced (JLS 14.11.2).
    fn label_kind(&self, pat: PatId<'db>) -> (bool, bool) {
        let body = &self.bwsm.body;
        match &body.pats[pat] {
            Pat::Wild => (true, false),
            Pat::TypeTest { .. } | Pat::Destructure { .. } | Pat::Bind { .. } => (false, true),
            Pat::Literal(e) => {
                let null = matches!(
                    &body.exprs[*e],
                    Expr::Literal(vlie_hir::Literal {
                        kind: vlie_hir::LiteralKind::Null
                    })
                );
                (false, null)
            }
            Pat::Or(pats) => pats.iter().fold((false, false), |(d, p), &sub| {
                let (sd, sp) = self.label_kind(sub);
                (d || sd, p || sp)
            }),
            Pat::Missing | Pat::Path(_) => (false, false),
        }
    }
}

#[cfg(test)]
mod tests;
