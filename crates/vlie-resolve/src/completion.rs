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
    BindingId, BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, IntroductionRule,
    PatternIntroduction, ScopeIdx, StmtId,
};
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{PrimitiveType, Type, TypeKind};

use crate::import_map::FileImportMap;

mod walker;
use walker::Walker;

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

/// Whether a resolved selector type makes its Java switch statement enhanced
/// (JLS 14.11.2): it is none of `char`, `byte`, `short`, `int`, their boxes,
/// `String`, or an enum.
///
/// An unresolved or error type returns `false`, so a missing type never drops
/// the fall-through edge past a switch's arms. `view` is the class view of
/// the body's compilation, which reads a library selector class.
pub fn selector_type_is_enhanced<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Primitive(p) => !matches!(
            p,
            PrimitiveType::Char | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Int
        ),
        TypeKind::Applied { base, .. } => {
            let fqn = base.fqn(db);
            let legacy_box = [
                WellKnownType::JavaLangString,
                WellKnownType::JavaLangCharacter,
                WellKnownType::JavaLangByte,
                WellKnownType::JavaLangShort,
                WellKnownType::JavaLangInteger,
            ]
            .into_iter()
            .any(|known| fqn.is(known));
            if legacy_box {
                return false;
            }
            !matches!(
                vlie_def::type_decl_in(db, view, *base).kind(db),
                vlie_def::DeclKind::Enum | vlie_def::DeclKind::Error
            )
        }
        TypeKind::Array { .. } => true,
        _ => false,
    }
}

/// Whether the statement a `Pattern` scope follows introduces the scope's
/// bindings into the rest of its block, by its JLS 6.3.2 rule: an `if`
/// whose abrupt branch can't complete normally and whose other branch can, a
/// loop no reachable `break` leaves, and neither left by a reachable `break`
/// to a label wrapping it.
///
/// `is_enhanced` reports whether a Java `switch` statement is enhanced by its
/// selector's inferred type (JLS 14.11.2), and is consulted only when a switch
/// has no `default`, no pattern or `null` label, no completing arm, and no
/// reachable `break`.
pub fn introduction_in_force<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    introduction: &PatternIntroduction<'db>,
    is_enhanced: &dyn Fn(ExprId<'db>) -> bool,
) -> bool {
    let completion = |stmt| {
        let mut walker = Walker::new(db, fim, func, bwsm);
        walker.is_enhanced = is_enhanced;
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

/// The nearest local variable named `name` visible at `scope` in `bwsm`,
/// skipping any conditional Java `Pattern` scope whose introduction is not in
/// force under `is_enhanced` (JLS 6.3.2).
pub fn local_named_in_force<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    is_enhanced: &dyn Fn(ExprId<'db>) -> bool,
) -> Option<BindingId<'db>> {
    local_named_in_force_matching(db, fim, func, bwsm, scope, name, is_enhanced, &|_| true)
}

/// Like [`local_named_in_force`], keeping only bindings for which `accepts`
/// returns `true`. A rejected nearer binding does not stop the walk outward to
/// an accepted outer binding of the same name.
#[expect(
    clippy::too_many_arguments,
    reason = "matches local_named_in_force with one caller predicate"
)]
pub fn local_named_in_force_matching<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    is_enhanced: &dyn Fn(ExprId<'db>) -> bool,
    accepts: &dyn Fn(BindingId<'db>) -> bool,
) -> Option<BindingId<'db>> {
    bwsm.scopes
        .variables_named(scope, name)
        .find(|&(declaring, binding)| {
            accepts(binding)
                && bwsm
                    .scopes
                    .get(declaring)
                    .and_then(|data| data.introduced_by.as_ref())
                    .is_none_or(|introduction| {
                        introduction_in_force(db, fim, func, bwsm, introduction, is_enhanced)
                    })
        })
        .map(|(_, binding)| binding)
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
    is_enhanced: &dyn Fn(ExprId<'db>) -> bool,
) -> Cow<'a, BodyScopes<'db>> {
    let out_of_force: Vec<ScopeIdx<'db>> = bwsm
        .scopes
        .iter()
        .filter(|(_, data)| {
            data.introduced_by
                .as_ref()
                .is_some_and(|i| !introduction_in_force(db, fim, func, bwsm, i, is_enhanced))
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
    /// The block of each `finally` after which javac's liveness is dead (see
    /// [`body_ends_alive`]), in the order the walk met them, unreachable
    /// ones included, as javac's `Flow.AliveAnalyzer.visitTry` warns
    /// `finally.cannot.complete` for each.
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

/// Whether javac's flow analysis is other than dead at the end of the block
/// of the Java body `bwsm`, with `exhaustive` as [`body_walks`] reads it.
///
/// It differs from [`BodyReachability::can_complete_normally`] only past an
/// unreachable statement, which javac reports once and then takes as
/// reachable. javac judges an initializer block by this (JLS 8.6, 8.7).
pub fn body_ends_alive<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    exhaustive: &FxHashSet<ExprId<'db>>,
) -> bool {
    let Some(root) = bwsm.body.body_expr else {
        return true;
    };
    let is_enhanced = |switch| exhaustive.contains(&switch);
    let mut walker = Walker::new(db, fim, func, bwsm);
    walker.is_enhanced = &is_enhanced;
    walker.revive_dead_code = true;
    walker.expr(root)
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
        let is_enhanced = |switch| self.exhaustive.contains(&switch);
        let mut walker = Walker::new(self.db, self.fim, self.func, self.bwsm);
        walker.is_enhanced = &is_enhanced;
        walker.walk_dead_code = true;
        walker.yield_completes = matches!(root, StatementRoot::Block(_));
        let can_complete_normally = walker.expr(root.body());
        // Reviving only lets more statements complete, so a `finally` javac
        // finds dead is among those 14.22 can't complete. One walk by
        // javac's liveness judges all of them.
        let abrupt_finallies = if walker.abrupt_finallies.is_empty() {
            Vec::new()
        } else {
            let mut revived = Walker::new(self.db, self.fim, self.func, self.bwsm);
            revived.is_enhanced = &is_enhanced;
            revived.yield_completes = walker.yield_completes;
            revived.revive_dead_code = true;
            revived.expr(root.body());
            revived.abrupt_finallies
        };
        BodyReachability {
            can_complete_normally,
            unreachable: walker.unreachable,
            reachable: walker.reachable,
            fall_throughs: walker.fall_throughs,
            completing_groups: walker.completing_groups,
            abrupt_finallies,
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

#[cfg(test)]
mod tests;
