// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The walk over one statement tree that JLS 14.22 is judged by.

use rustc_hash::FxHashSet;
use vlie_common::SyntaxKind;
use vlie_hir::{
    BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, LabelId, MatchArm, Pat, PatId, Stmt,
    StmtId, each_child,
};
use vlie_salsa::Db;
use vlie_types::constant::Constant;

use crate::constant::OnDemandConstants;
use crate::import_map::FileImportMap;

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

/// Whether control reaches the point after a statement, in the three states
/// of javac's `Flow.Liveness`. A walk that revives nothing only knows
/// `Alive` and `Dead`, which are JLS 14.22's answers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Liveness {
    Alive,
    Dead,
    /// Control gets here only through an unreachable statement already
    /// reported. javac reports nothing more after it, neither the next
    /// statement nor a missing `return`.
    Recovery,
}

impl Liveness {
    fn from(reached: bool) -> Self {
        if reached { Self::Alive } else { Self::Dead }
    }

    /// The liveness where two paths meet.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Alive, _) | (_, Self::Alive) => Self::Alive,
            (Self::Recovery, _) | (_, Self::Recovery) => Self::Recovery,
            (Self::Dead, Self::Dead) => Self::Dead,
        }
    }

    pub(super) fn is_dead(self) -> bool {
        self == Self::Dead
    }
}

pub(super) struct Walker<'a, 'db> {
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
    pub(super) broken: FxHashSet<ExprId<'db>>,
    /// The loops a reachable `continue` continues.
    continued: FxHashSet<ExprId<'db>>,
    /// Whether a `yield` leaves the switch expression whose arm is walked.
    yielded: bool,
    pub(super) unreachable: Vec<StmtId<'db>>,
    pub(super) reachable: Vec<StmtId<'db>>,
    /// Whether a switch statement is enhanced by its selector's inferred type
    /// (JLS 14.11.2), and so cannot complete normally by matching no label.
    /// Called only for a switch statement with no `default`, no pattern or
    /// `null` label, no completing arm, and no reachable `break`.
    pub(super) is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
    /// See [`BodyReachability::fall_throughs`].
    pub(super) fall_throughs: Vec<ExprId<'db>>,
    /// See [`BodyReachability::completing_groups`].
    pub(super) completing_groups: Vec<ExprId<'db>>,
    /// See [`BodyReachability::abrupt_finallies`].
    pub(super) abrupt_finallies: Vec<ExprId<'db>>,
    /// Whether statements no path reaches are walked too, for the switch
    /// groups they fall through; only a whole-body walk wants them.
    pub(super) walk_dead_code: bool,
    /// Whether a statement after one that can't complete normally is taken
    /// as reachable again, so the walk answers javac's liveness rather than
    /// 14.22 completion. javac's `Flow.AliveAnalyzer` reports an unreachable
    /// statement and analyzes on as if it were reachable, and reads that
    /// liveness for an initializer block and a `finally`. An empty statement
    /// revives nothing. `unreachable` then holds each statement javac
    /// reports.
    pub(super) revive_dead_code: bool,
}

impl<'a, 'db> Walker<'a, 'db> {
    pub(super) fn new(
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
            yielded: false,
            unreachable: Vec::new(),
            reachable: Vec::new(),
            is_enhanced: &|_| false,
            fall_throughs: Vec::new(),
            completing_groups: Vec::new(),
            abrupt_finallies: Vec::new(),
            walk_dead_code: false,
            revive_dead_code: false,
        }
    }

    fn constant(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        let (db, func, bwsm, fim, is_enhanced) =
            (self.db, self.func, self.bwsm, self.fim, self.is_enhanced);
        self.constants
            .get_or_insert_with(|| {
                OnDemandConstants::with_switches(db, func, bwsm, fim, is_enhanced)
            })
            .eval(expr)
    }

    fn stmt(&mut self, stmt: StmtId<'db>, entered: Liveness) -> Liveness {
        #[cfg(test)]
        tests::STATEMENTS_WALKED.set(tests::STATEMENTS_WALKED.get() + 1);
        self.reachable.push(stmt);
        // A `yield` starts a path of its own to the point after its switch
        // expression, so one in dead code makes the rest of the statement
        // reachable to javac (`Flow.AliveAnalyzer.visitSwitchExpression`).
        let given = self.enter_switch_expressions(HirNode::Stmt(stmt));
        let entered = entered.or(Liveness::from(given));
        match &self.bwsm.body.stmts[stmt] {
            // A local variable declaration completes normally whatever its
            // initializer does.
            Stmt::Let { .. } => entered,
            Stmt::Expr(expr) => self.expr(*expr, entered),
        }
    }

    /// Walks the statements of a block in order, each reachable only when
    /// the one before it can complete normally, and answers the liveness
    /// after the last.
    fn sequence(&mut self, stmts: &[StmtId<'db>], entered: Liveness) -> Liveness {
        if self.revive_dead_code {
            return stmts.iter().fold(entered, |alive, &stmt| {
                if !alive.is_dead() {
                    return self.stmt(stmt, alive);
                }
                self.unreachable.push(stmt);
                if self.is_empty_statement(stmt) {
                    return Liveness::Dead;
                }
                self.stmt(stmt, Liveness::Recovery)
            });
        }
        for (i, &stmt) in stmts.iter().enumerate() {
            if self.stmt(stmt, entered).is_dead() {
                if let Some(&next) = stmts.get(i + 1) {
                    self.unreachable.push(next);
                }
                self.walk_dead(&stmts[i + 1..]);
                return Liveness::Dead;
            }
        }
        entered
    }

    fn is_empty_statement(&self, stmt: StmtId<'db>) -> bool {
        self.bwsm
            .source_map
            .stmt_map_back
            .get(stmt)
            .and_then(Option::as_ref)
            .is_some_and(|ptr| ptr.kind == SyntaxKind::EMPTY_STMT)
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
        dead.is_enhanced = self.is_enhanced;
        dead.targets = self.targets.clone();
        dead.walk_dead_code = true;
        dead.constants = self.constants.take();
        for &stmt in stmts {
            dead.stmt(stmt, Liveness::Alive);
        }
        self.constants = dead.constants.take();
        self.fall_throughs.extend(dead.fall_throughs);
        self.completing_groups.extend(dead.completing_groups);
        self.abrupt_finallies.extend(dead.abrupt_finallies);
    }

    /// Walks the arms of the switch expressions among the expressions `stmt`
    /// evaluates itself, and answers whether one of them gets a value from an
    /// arm. Records the `break`s and `continue`s that leave such a switch for
    /// the statements enclosing `stmt` that they name. No legal jump leaves a
    /// switch expression, but javac still lets an erroneous one leave its
    /// target when it analyzes flow past the error, so a loop such a `break`
    /// names can complete normally and the statement after it stays reachable
    /// (REQ-5352).
    fn enter_switch_expressions(&mut self, stmt: HirNode<'db>) -> bool {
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
        let mut given = false;
        for switch in switches {
            let Expr::Match { arms, .. } = &body.exprs[switch] else {
                continue;
            };
            for arm in arms.iter() {
                let mut arm_walk = Walker::new(self.db, self.fim, self.func, self.bwsm);
                arm_walk.is_enhanced = self.is_enhanced;
                arm_walk.targets = self.targets.clone();
                arm_walk.revive_dead_code = self.revive_dead_code;
                let after = arm_walk.expr(arm.body, Liveness::Alive);
                // A rule's expression is its value; a block gives one by a
                // `yield` alone.
                given |= arm_walk.yielded
                    || !after.is_dead() && !matches!(body.exprs[arm.body], Expr::Block { .. });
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
        given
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

    /// The liveness after the statement `expr`, entered with the liveness
    /// `entered`, which isn't `Dead`. Records the jumps it makes reachably.
    pub(super) fn expr(&mut self, expr: ExprId<'db>, entered: Liveness) -> Liveness {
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
                        let after = self.with_target(target, |w| w.sequence(&stmts, entered));
                        after.or(Liveness::from(self.broken.contains(&expr)))
                    }
                    None => self.sequence(&stmts, entered),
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
                let after_then = self.expr(then_branch, entered);
                match else_branch {
                    Some(else_branch) => self.expr(else_branch, Liveness::Alive).or(after_then),
                    None => Liveness::Alive,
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
                self.with_target(target, |w| w.after_loop(expr, loop_body, step, entered))
            }
            Expr::Break { label, .. } => {
                if let Some(target) = self.break_target(*label) {
                    self.broken.insert(target);
                }
                Liveness::Dead
            }
            Expr::Continue { label } => {
                if let Some(target) = self.continue_target(*label) {
                    self.continued.insert(target);
                }
                Liveness::Dead
            }
            // A `yield` leaves the switch expression it is in, and like a
            // `break` outside every loop, one in none ends its path all the
            // same (javac's `Flow` records the exit of either).
            Expr::Yield { .. } => {
                self.yielded = true;
                Liveness::Dead
            }
            Expr::Return { .. } | Expr::Throw(_) => Liveness::Dead,
            Expr::Synchronized { body: inner, .. } => {
                let inner = *inner;
                self.expr(inner, entered)
            }
            Expr::Try {
                body: try_body,
                catches,
                finally,
                ..
            } => {
                let (try_body, finally) = (*try_body, *finally);
                let catch_bodies: Vec<ExprId<'db>> = catches.iter().map(|c| c.body).collect();
                self.after_try(try_body, &catch_bodies, finally, entered)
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
                self.with_target(target, |w| w.after_switch(expr, &arms))
            }
            // Every other expression is an expression statement, which
            // completes normally.
            _ => entered,
        }
    }

    /// The liveness after a `while`, basic `for`, enhanced `for` or `do`, desugared to
    /// `loop { if (!cond) break; … }`, with the condition test in the loop's
    /// step for a `do` and missing for a `for` with no condition.
    fn after_loop(
        &mut self,
        loop_expr: ExprId<'db>,
        loop_body: ExprId<'db>,
        step: Option<ExprId<'db>>,
        entered: Liveness,
    ) -> Liveness {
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
        // Every loop but a `do` tests its condition, or enters its body,
        // however control got to the loop.
        let at_test = if do_test.is_some() {
            let after_body = self.expr(loop_body, entered);
            after_body.or(Liveness::from(self.continued.contains(&loop_expr)))
        } else {
            let contained = &stmts[usize::from(test.is_some())..];
            // The contained statement is reachable unless the condition is
            // the constant `false`.
            if constant == Some(false) {
                self.unreachable.extend(contained.first().copied());
            }
            if constant != Some(false) {
                self.sequence(contained, Liveness::Alive);
            } else if self.revive_dead_code {
                self.sequence(contained, Liveness::Recovery);
            } else {
                self.walk_dead(contained);
            }
            Liveness::Alive
        };
        // A loop with no condition, or the constant `true`, leaves only by a
        // `break`.
        let by_condition = if test.is_some() && constant != Some(true) {
            at_test
        } else {
            Liveness::Dead
        };
        by_condition.or(Liveness::from(self.broken.contains(&loop_expr)))
    }

    /// The liveness after a `try`. It completes normally when its block or
    /// a `catch` does and its `finally`, if any, does; a jump out of the block or a `catch` counts
    /// only when the `finally` can complete normally (JLS 14.22).
    fn after_try(
        &mut self,
        try_body: ExprId<'db>,
        catches: &[ExprId<'db>],
        finally: Option<ExprId<'db>>,
        entered: Liveness,
    ) -> Liveness {
        let outer_broken = std::mem::take(&mut self.broken);
        let outer_continued = std::mem::take(&mut self.continued);
        let outer_yielded = std::mem::take(&mut self.yielded);
        let mut after = self.expr(try_body, entered);
        for &catch in catches {
            after = after.or(self.expr(catch, Liveness::Alive));
        }
        let guarded_broken = std::mem::replace(&mut self.broken, outer_broken);
        let guarded_continued = std::mem::replace(&mut self.continued, outer_continued);
        let guarded_yielded = std::mem::replace(&mut self.yielded, outer_yielded);
        if let Some(f) = finally
            && self.expr(f, Liveness::Alive).is_dead()
        {
            self.abrupt_finallies.push(f);
            return Liveness::Dead;
        }
        self.broken.extend(guarded_broken);
        self.continued.extend(guarded_continued);
        self.yielded |= guarded_yielded;
        after
    }

    /// The liveness after a `switch` statement. It completes normally when
    /// it has no arms, an arm can complete normally, a reachable `break` leaves it, or it is an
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
    fn after_switch(&mut self, switch: ExprId<'db>, arms: &[MatchArm<'db>]) -> Liveness {
        let mut after = Liveness::from(arms.is_empty());
        let mut has_default = false;
        let mut enhanced = false;
        for (i, arm) in arms.iter().enumerate() {
            let (default, pattern) = self.label_kind(arm.pat);
            has_default |= default;
            enhanced |= pattern;
            let after_arm = self.expr(arm.body, Liveness::Alive);
            let completes = !after_arm.is_dead();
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
                // A rule whose end isn't dead leaves the switch as by a
                // `break`.
                _ if self.is_switch_rule(arm) => after = after.or(Liveness::from(completes)),
                _ => after = after.or(after_arm),
            }
        }
        if after == Liveness::Alive || self.broken.contains(&switch) {
            return Liveness::Alive;
        }
        if has_default || enhanced || (self.is_enhanced)(switch) {
            return after;
        }
        Liveness::Alive
    }

    /// Whether `arm` is a rule `case L ->`. The block of a colon-form group is
    /// made for it and so has no source of its own.
    fn is_switch_rule(&self, arm: &MatchArm<'db>) -> bool {
        self.bwsm
            .source_map
            .expr_map_back
            .get(arm.body)
            .is_some_and(Option::is_some)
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
pub(super) mod tests {
    std::thread_local! {
        /// The statements walked on this thread, by every walker.
        pub(crate) static STATEMENTS_WALKED: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
    }
}
