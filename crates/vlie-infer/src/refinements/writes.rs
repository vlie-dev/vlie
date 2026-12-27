// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::{
    BindingId, BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass,
    InnerMember, ScopeIdx, each_child,
};
use vlie_salsa::Db;

use crate::context::InferenceContext;
use crate::walk::resolve_narrow_target;

use super::{NarrowTarget, resolve_local};

/// K17005/K17006: the local `var`s of a Kotlin body that a closure inside
/// it reassigns, and where a smart cast on each is unstable.
///
/// kotlinc's `FirLocalVariableAssignmentAnalyzer` makes such a variable
/// unstable once its traversal enters the capturing closure, and inside
/// every closure that does not run in place, since that closure can run
/// after any write. A read before the first capturing closure and outside
/// such closures keeps its smart cast
/// (`CapturedVariableReadBeforeClosureIsClean.kt`,
/// `CapturedVariableSmartcastImpossibleReadInEarlierClosure.kt`).
#[derive(Debug, Default)]
pub(crate) struct CapturedLocals<'db> {
    captures: FxHashMap<BindingId<'db>, Vec<Capture<'db>>>,
    /// The declaring scope of each captured local.
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
    /// Each lambda of the body, by the scope its parameters live in.
    lambdas: FxHashMap<ScopeIdx<'db>, ExprId<'db>>,
}

/// One write that can reassign a local from a closure.
#[derive(Clone, Debug)]
struct Capture<'db> {
    /// The closure the write runs in.
    closure: CapturingClosure<'db>,
    /// What the write stores.
    stores: Stored,
}

/// The closure a capturing write runs in.
#[derive(Clone, Debug)]
enum CapturingClosure<'db> {
    /// The lambdas and local functions around the write that the local's
    /// declaring scope encloses, the outermost first, each with where it is
    /// entered. Which of them runs in place is known only once the walk
    /// selects the call it is an argument of.
    Lambdas(SmallVec<[(ExprId<'db>, TextSize); 2]>),
    /// A deferred member body of a class the body declares (method, local
    /// class member, or closure inside a member body), together with any
    /// enclosing lambdas in the scanned body around the class's declaration.
    Member {
        lambdas: SmallVec<[(ExprId<'db>, TextSize); 2]>,
        class_start: TextSize,
    },
}

impl<'db> CapturingClosure<'db> {
    /// Where the closure that can run the write after the code around it is
    /// entered: the outermost lambda around the write that doesn't run in
    /// place, since kotlinc's `FirLocalVariableAssignmentAnalyzer` makes a
    /// local unstable only on entering such a closure. `None` when every
    /// lambda around the write runs in place, so the write is an ordinary
    /// one of the code around it
    /// (`CapturedVariableWrittenInPlaceIsClean.kt`).
    fn entered(&self, runs_in_place: &impl Fn(ExprId<'db>) -> bool) -> Option<TextSize> {
        match self {
            CapturingClosure::Lambdas(lambdas) => lambdas
                .iter()
                .find(|(lambda, _)| !runs_in_place(*lambda))
                .map(|&(_, entered_at)| entered_at),
            CapturingClosure::Member {
                lambdas,
                class_start,
            } => lambdas
                .iter()
                .find(|(lambda, _)| !runs_in_place(*lambda))
                .map(|&(_, entered_at)| entered_at)
                .or(Some(*class_start)),
        }
    }
}

/// What the capturing writes of a local store.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Stored {
    /// Each write stores the literal `null`, which keeps no non-null
    /// narrowing and every nullable one.
    OnlyNull,
    /// Some write stores another value, whose type the scan doesn't know.
    Values,
}

/// A smart-cast read of a local, as [`CapturedLocals::is_unstable`] judges
/// it.
#[derive(Copy, Clone, Debug)]
pub(crate) struct LocalRead<'db> {
    /// The scope the read sits in.
    pub(crate) scope: ScopeIdx<'db>,
    /// Where the read starts.
    pub(crate) at: TextSize,
    /// Whether the narrowed type the read needs excludes `null`.
    pub(crate) narrowed_to_non_null: bool,
}

impl<'db> CapturedLocals<'db> {
    /// Whether the body has no closure writes at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.captures.is_empty()
    }

    /// Whether `binding` has any candidate closure write in the body (before
    /// filtering by `runs_in_place`).
    pub(crate) fn has_captures(&self, binding: BindingId<'db>) -> bool {
        self.captures.contains_key(&binding)
    }

    /// Whether some closure of the body that doesn't run in place, as
    /// `runs_in_place` judges each lambda, reassigns `binding`.
    pub(crate) fn reassigns(
        &self,
        binding: BindingId<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        self.captures.get(&binding).is_some_and(|captures| {
            captures
                .iter()
                .any(|capture| capture.closure.entered(&runs_in_place).is_some())
        })
    }

    /// Whether a smart cast on `binding` at `read` is unstable: a write that
    /// can break the narrowing runs in a closure that doesn't run in place
    /// and starts before the read, or the read is inside a closure the
    /// local's declaring scope encloses and that `runs_in_place` doesn't
    /// accept, which can run after any capturing write.
    pub(crate) fn is_unstable(
        &self,
        binding: BindingId<'db>,
        scopes: &BodyScopes<'db>,
        read: &LocalRead<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        let Some(captures) = self.captures.get(&binding) else {
            return false;
        };
        let mut captured = false;
        for capture in captures {
            if capture.stores == Stored::OnlyNull && !read.narrowed_to_non_null {
                continue;
            }
            let Some(entered_at) = capture.closure.entered(&runs_in_place) else {
                continue;
            };
            if entered_at < read.at {
                return true;
            }
            captured = true;
        }
        if !captured {
            return false;
        }
        let Some(&declared) = self.declared_in.get(&binding) else {
            return false;
        };
        lambdas_within(scopes, declared, read.scope)
            .filter_map(|scope| self.lambdas.get(&scope))
            .any(|&lambda| !runs_in_place(lambda))
    }

    fn record(&mut self, binding: BindingId<'db>, closure: CapturingClosure<'db>, stores: Stored) {
        self.captures
            .entry(binding)
            .or_default()
            .push(Capture { closure, stores });
    }
}

/// The captured locals of `bwsm`, the body of the Kotlin function `func`.
///
/// A write is a simple or compound assignment or an increment or decrement
/// of a local `var` of `func`. It captures the variable when it can run
/// after the code around it, as kotlinc's capture analysis decides:
///
/// - inside a lambda or local function (both lower to `Expr::Lambda`) that
///   the variable's declaring scope strictly encloses;
/// - in a method of an anonymous object, at any depth of nested objects;
/// - in any member body of a local class;
/// - inside a closure within any of those member bodies, or inside an
///   anonymous object that a closure of an enclosing body creates.
///
/// A write directly in an anonymous object's `init` block, property
/// initializer or accessor runs in place and captures nothing: kotlinc
/// records no capture for those bodies
/// (`CapturedVariableInAnonymousObjectInPlaceBodiesIsClean.kt`).
///
/// kotlinc keeps a smart cast whose capturing writes all store a subtype of
/// the narrowed type. The scan knows the stored type only for the literal
/// `null`. A write in a lambda counts whatever it stores, but a write in a
/// member body counts only when it stores `null`, because only that member
/// body's inference types the value
/// (`CapturedVariableCallbackInMemberBodyIsClean.kt`).
///
/// The members of a class declared in the body are bodies of their own,
/// which [`vlie_hir::inner_class_bodies`] lists. A name in one resolves as
/// Kotlin resolves it: to a local of the member body first, then to the
/// nearest local of the bodies around the class
/// ([`vlie_resolve::captured_local`]), before any member of an implicit
/// receiver. Only the scope trees are read, never a member body's
/// inference, which reads this body's own.
pub(crate) fn compute_captured_mutated_locals<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> CapturedLocals<'db> {
    let closures = Closures::of(bwsm);
    let mut captured = CapturedLocals::default();
    for (id, expr) in bwsm.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // Only a write inside a lambda can capture, so resolve no other.
        let scope = bwsm.scopes.scope_of(id);
        if !in_lambda(&bwsm.scopes, scope) {
            continue;
        }
        let Some(binding) = resolve_local(target, &bwsm.body, &bwsm.scopes) else {
            continue;
        };
        if !bwsm.body.bindings[binding].is_mutable {
            continue;
        }
        if let Some(closure) = closures.capturing_closure(bwsm, binding, scope) {
            captured.record(binding, closure, stored_by(&bwsm.body, expr));
        }
    }
    let anonymous = (0..bwsm.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
    let local = (0..bwsm.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
    for class in anonymous.chain(local) {
        for member in vlie_hir::inner_class_bodies(db, func, class) {
            record_member_writes(db, func, bwsm, &closures, member, &mut captured);
        }
    }
    captured.declared_in = captured
        .captures
        .keys()
        .filter_map(|&binding| Some((binding, *closures.declared_in.get(&binding)?)))
        .collect();
    captured.lambdas = closures
        .lambdas
        .iter()
        .map(|(&scope, lambda)| (scope, lambda.expr))
        .collect();
    captured
}

/// What the write `expr` of `body` stores.
fn stored_by<'db>(body: &vlie_hir::Body<'db>, expr: &Expr<'db>) -> Stored {
    match expr {
        Expr::Assign { value, .. } if super::is_null_expr(*value, &body.exprs) => Stored::OnlyNull,
        _ => Stored::Values,
    }
}

/// A lambda of the body under scan.
struct Lambda<'db> {
    expr: ExprId<'db>,
    /// Where kotlinc enters it: its own start, or for a call argument the
    /// end of the call's other arguments, which kotlinc resolves first
    /// (`CapturedVariableReadInLaterCallArgumentIsClean.kt`).
    entered_at: TextSize,
}

/// The lambdas of the body under scan, by the scope each one's parameters
/// and top-level locals live in, and the declaring scope of each binding.
struct Closures<'db> {
    lambdas: FxHashMap<ScopeIdx<'db>, Lambda<'db>>,
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
}

impl<'db> Closures<'db> {
    fn of(bwsm: &BodyWithSourceMap<'db>) -> Self {
        let entered_after = arguments_end_by_lambda(bwsm);
        let lambdas = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                Expr::Lambda { body, .. } => {
                    let start = bwsm.source_map.expr_range(id).start();
                    let entered_at = entered_after.get(&id).map_or(start, |&end| end.max(start));
                    Some((
                        lambda_boundary_scope(*body, &bwsm.scopes)?,
                        Lambda {
                            expr: id,
                            entered_at,
                        },
                    ))
                }
                _ => None,
            })
            .collect();
        let declared_in = bwsm
            .scopes
            .iter()
            .flat_map(|(scope, data)| data.bindings.iter().map(move |&b| (b, scope)))
            .collect();
        Self {
            lambdas,
            declared_in,
        }
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, each with where it is entered.
    fn enclosing_lambdas(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> SmallVec<[(ExprId<'db>, TextSize); 2]> {
        let Some(&declared) = self.declared_in.get(&binding) else {
            return SmallVec::new();
        };
        let mut lambdas: SmallVec<[(ExprId<'db>, TextSize); 2]> =
            lambdas_within(&bwsm.scopes, declared, scope)
                .filter_map(|at| self.lambdas.get(&at))
                .map(|lambda| (lambda.expr, lambda.entered_at))
                .collect();
        lambdas.reverse();
        lambdas
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, which a write at `scope`
    /// reassigns `binding` from. `None` when no such lambda exists.
    fn capturing_closure(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> Option<CapturingClosure<'db>> {
        let lambdas = self.enclosing_lambdas(bwsm, binding, scope);
        (!lambdas.is_empty()).then_some(CapturingClosure::Lambdas(lambdas))
    }
}

/// The scopes of the lambdas around `scope` that `declared`, a scope around
/// it, strictly encloses, nearest first. They come from the scope index, so
/// the statements between them cost nothing.
fn lambdas_within<'a, 'db>(
    scopes: &'a BodyScopes<'db>,
    declared: ScopeIdx<'db>,
    scope: ScopeIdx<'db>,
) -> impl Iterator<Item = ScopeIdx<'db>> + 'a {
    scopes
        .lambda_scopes(scope)
        .take_while(move |&lambda| scopes.strictly_encloses(declared, lambda))
}

/// For each lambda passed as a call or constructor argument, where the
/// call's other arguments end: kotlinc enters a call's lambda arguments
/// after its other arguments.
fn arguments_end_by_lambda<'db>(bwsm: &BodyWithSourceMap<'db>) -> FxHashMap<ExprId<'db>, TextSize> {
    let body = &bwsm.body;
    let lambda_of = |mut arg: ExprId<'db>| {
        while let Expr::Annotated { expr, .. } = &body.exprs[arg] {
            arg = *expr;
        }
        matches!(body.exprs[arg], Expr::Lambda { .. }).then_some(arg)
    };
    let mut out = FxHashMap::default();
    for (_, expr) in body.exprs.iter() {
        let (Expr::Call { args, .. } | Expr::New { args, .. }) = expr else {
            continue;
        };
        let others_end = args
            .iter()
            .filter(|&&arg| lambda_of(arg).is_none())
            .map(|&arg| bwsm.source_map.expr_range(arg).end())
            .max();
        let Some(others_end) = others_end else {
            continue;
        };
        for lambda in args.iter().filter_map(|&arg| lambda_of(arg)) {
            out.insert(lambda, others_end);
        }
    }
    out
}

/// Record the locals of `func` that the writes of `member`, a body inside
/// a class `func`'s body declares, capture.
fn record_member_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    closures: &Closures<'db>,
    member: FunctionLoc<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    let member_body = vlie_hir::function_body(db, member);
    let mut placement = None;
    for (id, expr) in member_body.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // A `LocalRef` names a local of the member body itself, and a
        // qualified target such as `this.x` names no local at all.
        let Expr::Path(path) = &member_body.body.exprs[target] else {
            continue;
        };
        let [name] = &path.segments[..] else {
            continue;
        };
        if member_body.scopes.local_named(target, name).is_some() {
            continue;
        }
        let Some(local) = vlie_resolve::captured_local(db, member, name) else {
            continue;
        };
        if local.owner != func || !bwsm.body.bindings[local.binding].is_mutable {
            continue;
        }
        // Only the member body's inference types any other stored value.
        let stores = stored_by(&member_body.body, expr);
        if stores != Stored::OnlyNull {
            continue;
        }
        let Some(placement) = placement
            .get_or_insert_with(|| MemberPlacement::of(db, func, bwsm, member))
            .as_ref()
        else {
            return;
        };
        let in_closure = in_lambda(&member_body.scopes, member_body.scopes.scope_of(id));
        let lambdas = closures.enclosing_lambdas(bwsm, local.binding, placement.scope);
        if placement.deferred || in_closure {
            captured.record(
                local.binding,
                CapturingClosure::Member {
                    lambdas,
                    class_start: placement.class_start,
                },
                stores,
            );
        } else if !lambdas.is_empty() {
            // A direct anonymous-object `init` block or property initializer
            // runs in place when the object is constructed, so it captures
            // only if an enclosing lambda does not run in place.
            captured.record(local.binding, CapturingClosure::Lambdas(lambdas), stores);
        }
    }
}

/// Where a member body sits relative to the body under scan, which
/// declares the outermost class around it.
struct MemberPlacement<'db> {
    /// The scope of the body under scan where that class is declared.
    scope: ScopeIdx<'db>,
    /// Where that class's declaration or creation starts.
    class_start: TextSize,
    /// Whether the member body runs later than that declaration: it is a
    /// method of an anonymous object, a member of a local class, or a body
    /// of a class that a closure of an intermediate body creates, or it
    /// lies inside such a body.
    deferred: bool,
}

impl<'db> MemberPlacement<'db> {
    fn of(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        member: FunctionLoc<'db>,
    ) -> Option<Self> {
        let mut deferred = false;
        let mut inner = member;
        // The path from `member` up to `func` is as long as the classes
        // around `member` inside `func` are deep, so this loop ends.
        loop {
            let step = inner.inner_step(db)?;
            deferred |= matches!(step.class, InnerClass::Local(_))
                || matches!(step.member, InnerMember::Method(_));
            let site = vlie_resolve::capture_site(db, inner)?;
            if site.owner == func {
                let class_start = class_declaration_start(bwsm, site.class)?;
                return Some(Self {
                    scope: site.scope,
                    class_start,
                    deferred,
                });
            }
            deferred |= in_lambda(&site.body.scopes, site.scope);
            inner = site.owner;
        }
    }
}

/// Where `class`, a class `bwsm` declares, is created or declared.
fn class_declaration_start(bwsm: &BodyWithSourceMap<'_>, class: InnerClass) -> Option<TextSize> {
    let site = match class {
        InnerClass::Anonymous(i) => bwsm
            .body
            .anonymous_classes
            .get(i as usize)?
            .declaration_site
            .as_ref()?,
        InnerClass::Local(i) => &bwsm.body.local_classes.get(i as usize)?.declaration_site,
    };
    Some(site.range.start())
}

/// Whether `scope` is inside a lambda or local function of its body.
fn in_lambda<'db>(scopes: &BodyScopes<'db>, scope: ScopeIdx<'db>) -> bool {
    scopes.lambda_scopes(scope).next().is_some()
}

/// The `ScopeKind::Lambda` scope that owns `lambda_body`'s bindings (its
/// parameters and any top-level `val`/`var` in its body): the nearest lambda
/// scope at or around the body's own scope, which may be a nested `Block`
/// scope, read from the scope index.
fn lambda_boundary_scope<'db>(
    lambda_body: ExprId<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<ScopeIdx<'db>> {
    let scope = *scopes.expr_scopes.get(&lambda_body)?;
    scopes.lambda_scopes(scope).next()
}

fn written_target<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Assign { target, .. }
        | Expr::CompoundAssign { target, .. }
        | Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => Some(*target),
        _ => None,
    }
}

/// Collect writes that can invalidate earlier facts in a guard or loop.
pub(crate) fn collect_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    let mut assigned = FxHashSet::default();
    let mut pending = vec![HirNode::Expr(root)];
    let mut seen = FxHashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let HirNode::Expr(id) = node
            && let Some(target) = written_target(&body.exprs[id])
            && let Some(key) = resolve_narrow_target(ctx, target)
        {
            assigned.insert(key);
        }
        each_child(body, node, |child| pending.push(child));
    }
    assigned
}
