// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect syntactic local writes, closure placements and their order before
//! inference assigns a type to any of the values.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir_queries::{
    BindingId, BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, InnerClass, InnerMember,
    NarrowTarget, ScopeIdx,
};
use vlie_inference_flow_facts::resolve_local;
use vlie_salsa::Db;

use super::order::{Order, Place, last_before};
use super::{
    AnonymousObject, CandidateWrite, CapturedLocals, Creation, DelayedArgument, EnclosingFunction,
    Fork, InitializerPlacement, InitializerWrite, LambdaSite, MemberPlacement, WriteClosure,
    creation_of, lambdas_within, unwrapped_target, written_target,
};

/// The captured locals of `bwsm`, the body of the Kotlin function `func`.
///
/// A write is a simple or compound assignment or an increment or decrement
/// of a local `var` of `func`. It is a candidate when it can run after the
/// code around it, as kotlinc's capture analysis decides:
///
/// - inside a lambda or local function (both lower to `Expr::Lambda`) that
///   the variable's declaring scope strictly encloses;
/// - in a method of an anonymous object, at any depth of nested objects;
/// - in any member body of a local class;
/// - inside a closure within any of those member bodies, or inside an
///   anonymous object that a closure of an enclosing body creates.
///
/// A write directly in an anonymous object's `init` block, property
/// initializer or accessor runs in place, and breaks only the smart casts
/// inside that object: kotlinc records no capture for those bodies outside it
/// (`CapturedVariableSmartcastImpossible_anonymous_object_in_place_write.kt`).
/// So does a write in the supertype arguments of the object.
/// A write can also break a smart cast in a closure created before it, as the
/// structure of the body decides.
///
/// kotlinc's `allAssignmentsPreserveType` keeps a smart cast whose
/// capturing writes all store a subtype of the narrowed type. The scan
/// records the write identities, and inference supplies their value types.
///
/// The members of a class declared in the body are bodies of their own,
/// which [`vlie_hir_queries::inner_class_bodies`] lists. A name in one resolves as
/// Kotlin resolves it: to a local of the member body first, then to the
/// nearest local of the bodies around the class
/// ([`vlie_name_resolution::captured_local`]), before any member of an implicit
/// receiver. Only the scope trees are read, never a member body's
/// inference, which reads this body's own.
pub fn compute_captured_mutated_locals<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> CapturedLocals<'db> {
    let mut captured = CapturedLocals {
        owner: Some(func),
        ..CapturedLocals::default()
    };
    record_body(&mut captured, func, bwsm, TextSize::default());
    let classes = (0..)
        .zip(&bwsm.body.anonymous_classes)
        .map(|(index, _)| InnerClass::Anonymous(index))
        .chain(
            (0..)
                .zip(&bwsm.body.local_classes)
                .map(|(index, _)| InnerClass::Local(index)),
        );
    let mut members = Vec::new();
    for class in classes {
        for member in vlie_hir_queries::inner_class_bodies(db, func, class) {
            let Some(placement) = MemberPlacement::of(db, func, bwsm, member, &captured) else {
                continue;
            };
            let body = vlie_hir_queries::function_body(db, member);
            record_body(&mut captured, member, &body, placement.offset);
            record_initializer(db, func, member, &body, &placement, &mut captured);
            captured.members.insert(member, placement);
            members.push(member);
        }
    }
    captured.delayed.sort_by_key(|argument| {
        (
            argument.range.start(),
            std::cmp::Reverse(argument.range.end()),
        )
    });
    if captured.lambdas.is_empty() && captured.members.is_empty() && captured.creations.is_empty() {
        return captured;
    }
    let scan = Scan {
        db,
        func,
        bwsm,
        order: Order::of(bwsm),
        declared_in: bwsm
            .scopes
            .iter()
            .flat_map(|(scope, data)| data.bindings.iter().map(move |&b| (b, scope)))
            .collect(),
    };
    let mut writes = scan.own_writes(&captured);
    for member in members {
        scan.member_writes(member, &mut captured, &mut writes);
    }
    scan.follow_closures(&captured, &mut writes);
    for write in writes {
        if write.candidate.closure.captures()
            || !write.candidate.objects.is_empty()
            || !write.candidate.follows.is_empty()
        {
            captured.record(write.binding, write.declared_in, write.candidate);
        }
    }
    captured
}

/// How the scope of a local has to enclose the one a closure is created in.
type Encloses<'db> = fn(&BodyScopes<'db>, ScopeIdx<'db>, ScopeIdx<'db>) -> bool;

/// The body whose locals the scan looks for.
struct Scan<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    order: Order<'a, 'db>,
    /// The declaring scope of each binding.
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
}

/// A write of a mutable local of the scanned body.
struct LocalWrite<'db> {
    binding: BindingId<'db>,
    declared_in: ScopeIdx<'db>,
    /// Where the scanned body performs the write.
    performed_at: Place,
    candidate: CandidateWrite<'db>,
}

impl<'db> Scan<'_, 'db> {
    /// The scope that declares `binding`, a `var` of the scanned body.
    fn mutable_in(&self, binding: BindingId<'db>) -> Option<ScopeIdx<'db>> {
        self.bwsm.body.bindings[binding]
            .is_mutable
            .then(|| self.declared_in.get(&binding).copied())
            .flatten()
    }

    /// The lambdas of the scanned body around `scope` that `declared_in`
    /// strictly encloses, the outermost first, each with where it starts.
    fn lambdas_around(
        &self,
        captured: &CapturedLocals<'db>,
        declared_in: ScopeIdx<'db>,
        scope: ScopeIdx<'db>,
    ) -> WriteClosure<'db> {
        let scopes = lambdas_within(&self.bwsm.scopes, declared_in, scope);
        let mut lambdas: SmallVec<[_; 2]> = captured
            .lambdas_in(self.func, scopes)
            .into_iter()
            .map(|site| (site.lambda, site.start))
            .collect();
        lambdas.reverse();
        WriteClosure {
            lambdas,
            deferred: None,
        }
    }

    /// The objects of the scanned body, in the scope of a local that
    /// `declared_in` declares, whose supertype arguments hold `at`.
    fn objects_around(
        &self,
        captured: &CapturedLocals<'db>,
        declared_in: ScopeIdx<'db>,
        at: TextSize,
    ) -> SmallVec<[AnonymousObject<'db>; 1]> {
        captured
            .creations_around(self.func, at)
            .filter(|creation| self.bwsm.scopes.encloses(declared_in, creation.scope))
            .map(|creation| (self.func, creation.class))
            .collect()
    }

    /// The writes the scanned body itself performs.
    fn own_writes(&self, captured: &CapturedLocals<'db>) -> Vec<LocalWrite<'db>> {
        let body = &self.bwsm.body;
        body.exprs
            .iter()
            .filter_map(|(id, expr)| {
                let target = unwrapped_target(body, written_target(expr)?);
                let binding = resolve_local(target, body, &self.bwsm.scopes)?;
                let declared_in = self.mutable_in(binding)?;
                let scope = self.bwsm.scopes.scope_of(id);
                let range = self.bwsm.source_map.expr_range_in_body(id);
                let end = last_before(range.end());
                Some(LocalWrite {
                    binding,
                    declared_in,
                    performed_at: self.order.expr(id, captured.position(end)),
                    candidate: CandidateWrite {
                        site: (self.func, id),
                        available_at: end,
                        closure: self.lambdas_around(captured, declared_in, scope),
                        objects: self.objects_around(captured, declared_in, range.start()),
                        follows: Vec::new(),
                    },
                })
            })
            .collect()
    }

    /// The writes that `member`, a body inside a class the scanned body
    /// declares, performs.
    fn member_writes(
        &self,
        member: FunctionLoc<'db>,
        captured: &mut CapturedLocals<'db>,
        writes: &mut Vec<LocalWrite<'db>>,
    ) {
        let Some(placement) = captured.members.get(&member).cloned() else {
            return;
        };
        let body = vlie_hir_queries::function_body(self.db, member);
        for (id, expr) in body.body.exprs.iter() {
            let Some(target) = written_target(expr) else {
                continue;
            };
            let target = unwrapped_target(&body.body, target);
            let Some(local) = captured_name(self.db, member, &body, target) else {
                continue;
            };
            let around =
                captured.lambdas_in(member, body.scopes.lambda_scopes(body.scopes.scope_of(id)));
            if let Some(initializer) = captured.initializers.get_mut(&placement.class)
                && initializer.member == member
            {
                initializer.writes.push(InitializerWrite {
                    expr: id,
                    target: NarrowTarget::Captured {
                        owner: local.owner,
                        binding: local.binding,
                    },
                    lambdas: around.iter().map(|site| site.lambda.1).collect(),
                });
            }
            if local.owner != self.func {
                continue;
            }
            let Some(declared_in) = self.mutable_in(local.binding) else {
                continue;
            };
            let mut closure = self.lambdas_around(captured, declared_in, placement.scope);
            closure.lambdas.extend(
                placement
                    .lambdas
                    .iter()
                    .copied()
                    .chain(around.iter().rev().map(|site| site.lambda))
                    .map(|lambda| (lambda, placement.class_range.start())),
            );
            closure.deferred = placement.deferred.then_some(placement.class_range.start());
            let range = body.source_map.expr_range_in_body(id) + placement.offset;
            let mut objects = placement.objects.clone();
            objects.extend(
                captured
                    .creations_around(member, range.start())
                    .map(|creation| (member, creation.class)),
            );
            objects.extend(self.objects_around(
                captured,
                declared_in,
                placement.class_range.start(),
            ));
            writes.push(LocalWrite {
                binding: local.binding,
                declared_in,
                performed_at: self.class_place(captured, placement.class, placement.class_range),
                candidate: CandidateWrite {
                    site: (member, id),
                    available_at: last_before(range.end()),
                    closure,
                    objects,
                    follows: Vec::new(),
                },
            });
        }
    }

    /// Where the scanned body declares or creates `class`, written at `range`.
    fn class_place(
        &self,
        captured: &CapturedLocals<'db>,
        class: InnerClass,
        range: TextRange,
    ) -> Place {
        let end = last_before(range.end());
        self.order.class(class, captured.position(end))
    }

    /// Record the closures whose creation each write can follow. A closure
    /// can run after assignments on its continuation, even when those
    /// assignments are not themselves captured.
    fn follow_closures(&self, captured: &CapturedLocals<'db>, writes: &mut [LocalWrite<'db>]) {
        let scopes = &self.bwsm.scopes;
        let lambdas = captured
            .lambdas
            .iter()
            .filter(|((body, _), _)| *body == self.func)
            .map(|(&(_, scope), site)| {
                let (_, lambda) = site.lambda;
                let place = self.order.expr(lambda, captured.position(site.start));
                let holds: Encloses<'db> = BodyScopes::strictly_encloses;
                (Fork::Lambda(lambda), scope, place, holds)
            });
        let members = (captured.members.values()).map(|member| (member.class, member.scope));
        let creations = (captured.creations.get(&self.func).into_iter().flatten())
            .map(|creation| (creation.class, creation.scope));
        let classes: FxHashMap<_, _> = members.chain(creations).collect();
        let classes = classes.into_iter().filter_map(|(class, scope)| {
            let holds: Encloses<'db> = BodyScopes::encloses;
            let range = class_declaration(self.bwsm, class)?;
            let place = self.class_place(captured, class, range);
            Some((Fork::Class(class), scope, place, holds))
        });
        let mut forks: Vec<_> = lambdas.chain(classes).collect();
        // The relation's equality is a Salsa dependency. Order its values
        // independently of hash-map iteration.
        forks.sort_unstable_by_key(|&(fork, ..)| match fork {
            Fork::Lambda(lambda) => (0, lambda.into_raw().into_u32()),
            Fork::Class(InnerClass::Anonymous(index)) => (1, index),
            Fork::Class(InnerClass::Local(index)) => (2, index),
        });
        for (fork, scope, place, holds) in forks {
            let after = self.order.after(&place);
            for write in writes.iter_mut() {
                if holds(scopes, write.declared_in, scope)
                    && after.reaches(&write.performed_at, write.declared_in)
                {
                    write.candidate.follows.push(fork);
                }
            }
        }
    }
}

/// Record the lambdas and the objects of `body` and how its calls order
/// their arguments, with positions moved by `offset` into the declaring body.
fn record_body<'db>(
    captured: &mut CapturedLocals<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    offset: TextSize,
) {
    let body = &bwsm.body;
    let range = |expr: ExprId<'db>| bwsm.source_map.expr_range_in_body(expr) + offset;
    let creations: Vec<_> = (0..)
        .zip(&body.anonymous_classes)
        .filter_map(|(index, _)| {
            let created = creation_of(bwsm, index)?;
            let Expr::NewAnonymous { args, .. } = &body.exprs[created] else {
                return None;
            };
            Some(Creation {
                class: InnerClass::Anonymous(index),
                scope: bwsm.scopes.scope_of(created),
                start: range(created).start(),
                args: args
                    .iter()
                    .map(|&arg| range(arg))
                    .reduce(TextRange::cover)?,
            })
        })
        .collect();
    if !creations.is_empty() {
        captured.creations.insert(func, creations);
    }
    // kotlinc evaluates the receiver of a safe call before the call itself.
    let safe_calls: FxHashSet<_> = body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::SafeCall { call, .. } => Some(*call),
            _ => None,
        })
        .collect();
    for (id, expr) in body.exprs.iter() {
        let (receiver, args) = match expr {
            Expr::Lambda { body, .. } => {
                if let Some(scope) = bwsm
                    .scopes
                    .lambda_scopes(bwsm.scopes.scope_of(*body))
                    .next()
                {
                    captured.lambdas.insert(
                        (func, scope),
                        LambdaSite {
                            lambda: (func, id),
                            start: range(id).start(),
                        },
                    );
                }
                continue;
            }
            Expr::Call { receiver, args, .. } => {
                (receiver.filter(|_| !safe_calls.contains(&id)), args)
            }
            Expr::NewAnonymous { args, .. } => (None, args),
            _ => continue,
        };
        let (lambdas, others): (SmallVec<[_; 2]>, SmallVec<[_; 2]>) = args
            .iter()
            .map(|&arg| unwrapped_target(body, arg))
            .partition(|&arg| matches!(body.exprs[arg], Expr::Lambda { .. }));
        let operands = receiver.iter().chain(args);
        if let Some(written) = operands
            .map(|&operand| range(operand))
            .reduce(TextRange::cover)
        {
            captured
                .operands
                .extend(lambdas.iter().map(|&lambda| ((func, lambda), written)));
        }
        // kotlinc enters a call's lambda arguments after its other arguments.
        if let Some(after) = others.iter().map(|&arg| range(arg).end()).max() {
            captured
                .delayed
                .extend(lambdas.iter().map(|&lambda| DelayedArgument {
                    range: range(lambda),
                    after,
                }));
        }
    }
}

/// Record `member` when it directly initializes an anonymous object of
/// `func` and names a local of a body around it.
fn record_initializer<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    member: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    placement: &MemberPlacement<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    if member.parent(db) == func
        && !placement.deferred
        && member
            .inner_step(db)
            .is_some_and(|step| step.member == InnerMember::ClassInit)
        && body
            .body
            .exprs
            .iter()
            .any(|(expr, _)| captured_name(db, member, body, expr).is_some())
    {
        captured.initializers.insert(
            placement.class,
            InitializerPlacement {
                member,
                writes: Vec::new(),
            },
        );
    }
}

/// The local of a body around `member` that `expr`, a simple name in it,
/// names. A `LocalRef` names a local of the member body itself, and a
/// qualified name such as `this.x` names no local at all.
fn captured_name<'db>(
    db: &'db dyn Db,
    member: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    expr: ExprId<'db>,
) -> Option<vlie_name_resolution::CapturedLocal<'db>> {
    let Expr::Path(path) = &body.body.exprs[expr] else {
        return None;
    };
    let [name] = &path.segments[..] else {
        return None;
    };
    if body.scopes.local_named(expr, name).is_some() {
        return None;
    }
    vlie_name_resolution::captured_local(db, member, name)
}

impl<'db> MemberPlacement<'db> {
    /// Locate a member body relative to the declaring body. `captured` holds
    /// the lambdas of every body between the two.
    fn of(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        member: FunctionLoc<'db>,
        captured: &CapturedLocals<'db>,
    ) -> Option<Self> {
        let mut deferred = false;
        let mut unrecorded = false;
        let mut lambdas = SmallVec::new();
        let mut objects = SmallVec::new();
        let mut function = None;
        let mut inner = member;
        // The path from `member` up to `func` is as long as the classes
        // around `member` inside `func` are deep, so this loop ends.
        loop {
            let step = inner.inner_step(db)?;
            deferred |= matches!(step.class, InnerClass::Local(_))
                || matches!(step.member, InnerMember::Method(_));
            unrecorded |= matches!(step.member, InnerMember::Accessor { .. });
            if function.is_none()
                && matches!(
                    step.member,
                    InnerMember::Method(_) | InnerMember::Accessor { .. }
                )
            {
                function = Some(EnclosingFunction {
                    lambda: None,
                    start: vlie_hir_queries::body_offset_in_ancestor(db, inner, func)?,
                });
            }
            let site = vlie_name_resolution::capture_site(db, inner)?;
            if matches!(site.class, InnerClass::Anonymous(_)) {
                objects.push((site.owner, site.class));
            }
            if site.owner == func {
                lambdas.reverse();
                return Some(Self {
                    class: site.class,
                    scope: site.scope,
                    class_range: class_declaration(bwsm, site.class)?,
                    offset: vlie_hir_queries::body_offset_in_ancestor(db, member, func)?,
                    deferred,
                    unrecorded,
                    lambdas,
                    objects,
                    function,
                });
            }
            let around =
                captured.lambdas_in(site.owner, site.body.scopes.lambda_scopes(site.scope));
            let owner_offset = captured.members.get(&site.owner)?.offset;
            let class_at = class_declaration(&site.body, site.class)?.start() + owner_offset;
            let creations: SmallVec<[_; 1]> =
                captured.creations_around(site.owner, class_at).collect();
            function =
                function.or_else(|| EnclosingFunction::nearest(&around, creations.iter().copied()));
            unrecorded |= !creations.is_empty();
            objects.extend(
                creations
                    .iter()
                    .map(|creation| (site.owner, creation.class)),
            );
            lambdas.extend(around.iter().map(|site| site.lambda));
            inner = site.owner;
        }
    }
}

/// Where `class`, a class `bwsm` declares, is written.
fn class_declaration(bwsm: &BodyWithSourceMap<'_>, class: InnerClass) -> Option<TextRange> {
    let site = match class {
        InnerClass::Anonymous(i) => bwsm
            .body
            .anonymous_classes
            .get(i as usize)?
            .declaration_site
            .as_ref()?,
        InnerClass::Local(i) => &bwsm.body.local_classes.get(i as usize)?.declaration_site,
    };
    Some(site.range_in_body())
}
