// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a Java statement can complete normally, and which statements are
//! unreachable (JLS 14.22).
//!
//! The structural HIR flow graph owns statement regions and their edges,
//! including abrupt transfers. Java's JLS 14.22 judgments specialize that
//! graph with on-demand loop constants and the caller's enhanced-switch
//! predicate. Name resolution reads the result to decide pattern-variable
//! scope (JLS 6.3.2) before diagnostic flow analysis exists.
//!
//! It never reads [`crate::constant::body_constants`]: that query resolves
//! every name of the body, and resolving a name can ask this module, so it
//! evaluates the few loop conditions it needs on demand.

use std::borrow::Cow;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::flow::{FlowControl, FlowSkeleton};
use vlie_hir_queries::{
    BindingId, BodyScopes, BodyWithSourceMap, ExprId, FunctionLoc, IntroductionRule,
    PatternIntroduction, ScopeIdx, StmtId,
};
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use crate::import_map::FileImportMap;

use crate::constant::OnDemandConstants;
use vlie_statement_flow::{CompletionReader, Liveness, graph_for_body};

/// Attach on-demand name-aware constants to the structural statement reader.
fn completion_reader<'a, 'db>(
    db: &'db dyn Db,
    fim: &'a FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    graph: Arc<FlowSkeleton<'db>>,
    is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
) -> CompletionReader<
    'a,
    'db,
    impl FnMut(ExprId<'db>) -> Option<vlie_type_model::constant::Constant> + 'a,
> {
    let mut constants = None;
    CompletionReader::with_graph(bwsm, graph, is_enhanced, move |expr| {
        constants
            .get_or_insert_with(|| {
                OnDemandConstants::with_switches(db, func, bwsm, fim, is_enhanced)
            })
            .eval(expr)
    })
}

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
    completion_with(
        completion_reader(db, fim, func, bwsm, graph_for_body(db, func, bwsm), &|_| {
            false
        }),
        stmt,
    )
}

/// [`completion`] of a structural graph region with the caller's Java rules.
fn completion_with<'db>(
    mut reader: CompletionReader<
        '_,
        'db,
        impl FnMut(ExprId<'db>) -> Option<vlie_type_model::constant::Constant>,
    >,
    stmt: ExprId<'db>,
) -> Completion {
    let can_complete_normally = !reader.expr(stmt, Liveness::Alive).is_dead();
    Completion {
        can_complete_normally,
        breaks_to_itself: reader.breaks_to(stmt),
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
    view: vlie_declaration_index::ClassViewKey<'db>,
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
                vlie_declaration_index::type_decl_in(db, view, *base).kind(db),
                vlie_declaration_types::DeclKind::Enum | vlie_declaration_types::DeclKind::Error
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
    let graph = graph_for_body(db, func, bwsm);
    let completion = |stmt| {
        let reader = completion_reader(db, fim, func, bwsm, Arc::clone(&graph), is_enhanced);
        completion_with(reader, stmt)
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
pub(crate) fn local_named_in_force_matching<'db>(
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
/// are walked from roots of their own (see [`body_walks`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyReachability<'db> {
    /// The root can complete normally, so control can reach its end.
    pub can_complete_normally: bool,
    /// javac takes the root's end as reached, and so reports what a body that
    /// can complete normally there lacks, a `return` or a `yield`. It is
    /// [`Self::can_complete_normally`] in a body with no unreachable
    /// statement. After one, javac goes on without reporting that the end is
    /// reached, until a statement such as a loop starts a path of its own.
    pub reaches_end: bool,
    /// Each statement 14.22 makes unreachable that follows a reachable one
    /// or begins a contained statement no reachable path enters.
    pub unreachable: Vec<StmtId<'db>>,
    /// Each statement javac reports as unreachable (`unreachable.stmt`), in
    /// the order it meets them: the ones in `unreachable`, and each one a
    /// jump in that dead code makes unreachable in turn, because javac takes
    /// the code after a statement it reports as reachable again.
    pub reported_unreachable: Vec<StmtId<'db>>,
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
            graph: graph_for_body(db, func, bwsm),
        }
        .read(root),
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
    bwsm.body.body_expr.is_none_or(|root| {
        block_ends_alive(db, fim, func, bwsm, root, &|switch| {
            exhaustive.contains(&switch)
        })
    })
}

/// [`body_ends_alive`] of the block `root` of the Java body `bwsm`, such as a
/// lambda's, which javac judges its missing result by (JLS 15.27.3).
/// `is_enhanced` answers as [`introduction_in_force`]'s does.
pub fn block_ends_alive<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    root: ExprId<'db>,
    is_enhanced: &dyn Fn(ExprId<'db>) -> bool,
) -> bool {
    let mut reader = completion_reader(
        db,
        fim,
        func,
        bwsm,
        graph_for_body(db, func, bwsm),
        is_enhanced,
    );
    reader.state.revive_dead_code = true;
    !reader.expr(root, Liveness::Alive).is_dead()
}

/// The 14.22 walks of the Java body `bwsm`: its block's, and the walk from
/// each nested statement root (lambda bodies and switch expression arms),
/// because the walk over statements doesn't enter expressions.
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
    let reader = Roots {
        db,
        fim,
        func,
        bwsm,
        exhaustive,
        graph: graph_for_body(db, func, bwsm),
    };
    let body = match bwsm.body.body_expr {
        Some(root) => reader.read(root),
        None => BodyReachability::of_no_block(),
    };
    let roots: Vec<_> = statement_roots_in(&reader.graph)
        .into_iter()
        .map(|root| (root, reader.read(root)))
        .collect();
    let by_root = roots
        .iter()
        .enumerate()
        .map(|(index, (root, _))| (*root, index))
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
    /// The walk from each nested statement root (lambda bodies and switch
    /// expression arms), in arena ID order.
    pub roots: Vec<(ExprId<'db>, BodyReachability<'db>)>,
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
            reaches_end: true,
            unreachable: Vec::new(),
            reported_unreachable: Vec::new(),
            reachable: Vec::new(),
            fall_throughs: Vec::new(),
            completing_groups: Vec::new(),
            abrupt_finallies: Vec::new(),
        }
    }
}

/// The graph and policy inputs shared by all completion-region judgments.
struct Roots<'a, 'db> {
    db: &'db dyn Db,
    fim: &'a FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    exhaustive: &'a FxHashSet<ExprId<'db>>,
    graph: Arc<FlowSkeleton<'db>>,
}

impl<'a, 'db> Roots<'a, 'db> {
    /// The reachability of the statements under `root`, taken as reachable.
    fn read(&self, root: ExprId<'db>) -> BodyReachability<'db> {
        let is_enhanced = |switch| self.exhaustive.contains(&switch);
        let mut reader = completion_reader(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            Arc::clone(&self.graph),
            &is_enhanced,
        );
        reader.state.walk_dead_code = true;
        let can_complete_normally = !reader.expr(root, Liveness::Alive).is_dead();
        // Reviving only lets more statements complete, so javac finds dead
        // code or a dead `finally` only where 14.22 does. One walk by javac's
        // liveness judges all of them.
        let (reaches_end, reported_unreachable, abrupt_finallies) =
            if reader.state.unreachable.is_empty() && reader.state.abrupt_finallies.is_empty() {
                (can_complete_normally, Vec::new(), Vec::new())
            } else {
                let mut revived = completion_reader(
                    self.db,
                    self.fim,
                    self.func,
                    self.bwsm,
                    Arc::clone(&self.graph),
                    &is_enhanced,
                );
                revived.state.revive_dead_code = true;
                let end = revived.expr(root, Liveness::Alive);
                (
                    end == Liveness::Alive,
                    revived.state.unreachable,
                    revived.state.abrupt_finallies,
                )
            };
        BodyReachability {
            can_complete_normally,
            reaches_end,
            unreachable: reader.state.unreachable,
            reported_unreachable,
            reachable: reader.state.reachable,
            fall_throughs: reader.state.fall_throughs,
            completing_groups: reader.state.completing_groups,
            abrupt_finallies,
        }
    }
}

fn statement_roots_in<'db>(graph: &FlowSkeleton<'db>) -> Vec<ExprId<'db>> {
    let mut controls: Vec<_> = graph
        .controls()
        .filter_map(|(node, control)| Some((node.as_expr()?, control)))
        .collect();
    controls.sort_unstable_by_key(|(expr, _)| *expr);
    let mut roots = Vec::new();
    for (_, control) in controls {
        match control {
            FlowControl::Lambda { body, .. } => roots.push(*body),
            FlowControl::Match {
                arms,
                is_expression: true,
                ..
            } => {
                roots.extend(arms.iter().map(|arm| arm.body));
            }
            _ => {}
        }
    }
    roots
}
