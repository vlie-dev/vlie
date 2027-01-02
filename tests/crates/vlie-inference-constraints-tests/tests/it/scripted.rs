// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A policy that does what a test scripts, and the types and constraints its
//! sessions are about.

use std::cell::{Cell, RefCell};

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, Constraint, ForkPoint, InferVar, InferencePolicy,
    InferenceSession, Reduced, Rel, Resolution, StepSet,
};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

/// The call-site source most constraints here carry.
pub const CALL: BoundSource = BoundSource::Argument(0);

/// The most bounds one drain of a session's queue takes.
pub const STEP_LIMIT: u32 = 100_000;

/// A class type `p.name`, told from another by its name alone.
pub fn class<'db>(db: &'db dyn Db, name: &str) -> Type<'db> {
    let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]));
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// `elem[]`, the one compound type [`Scripted`] takes apart.
pub fn array<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::NotNull)
}

/// `(param) -> ret`, a type that names two others.
pub fn function<'db>(db: &'db dyn Db, param: Type<'db>, ret: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([param]),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    )
}

/// `t?`.
pub fn nullable<'db>(db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
    Type::new(db, t.kind(db).clone(), Nullability::Nullable)
}

/// A session with `N` open variables, and the types that denote them.
pub fn session<'db, const N: usize>(
    db: &'db dyn Db,
) -> (InferenceSession<'db>, [InferVarId; N], [Type<'db>; N]) {
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    let ids = [(); N].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let types = ids.map(|id| sess.var_type(db, id));
    (sess, ids, types)
}

/// `lhs <: rhs` from the call's first argument.
pub fn below<'db>(lhs: Type<'db>, rhs: Type<'db>) -> Constraint<'db> {
    related(lhs, Rel::Subtype, rhs, CALL)
}

/// `lhs = rhs` from the call's first argument.
pub fn same<'db>(lhs: Type<'db>, rhs: Type<'db>) -> Constraint<'db> {
    related(lhs, Rel::Equal, rhs, CALL)
}

pub fn related<'db>(
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
    source: BoundSource,
) -> Constraint<'db> {
    Constraint {
        lhs,
        rhs,
        rel,
        source,
    }
}

/// A constraint as a value assertions can compare.
pub type Seen<'db> = (Type<'db>, Rel, Type<'db>, BoundSource);

pub fn seen(c: Constraint<'_>) -> Seen<'_> {
    (c.lhs, c.rel, c.rhs, c.source)
}

/// What `id` is fixed to.
pub fn fixed<'db>(sess: &InferenceSession<'db>, id: InferVarId) -> Option<Type<'db>> {
    sess.var(id)
        .expect("a variable of the session")
        .instantiation
}

/// The bounds `id` holds, lower ones first, then upper ones, then equalities.
pub fn bounds<'db>(sess: &InferenceSession<'db>, id: InferVarId) -> Vec<Bound<'db>> {
    let var = sess.var(id).expect("a variable of the session");
    var.bounds.all().copied().collect()
}

/// Two upper bounds and the equalities they imply.
pub type ImpliedEqualities<'db> = (Type<'db>, Type<'db>, Vec<(Type<'db>, Type<'db>)>);

/// A policy whose reduction knows class types by identity and by the subtype
/// pairs a test declares, bounds a bare variable by the other side, and takes
/// `S[] REL T[]` apart into `S = T`. Every other answer is scripted, and the
/// calls it gets are recorded.
#[derive(Default)]
pub struct Scripted<'db> {
    /// The pairs `(S, T)` of ground types where `S <: T`.
    pub subtypes: Vec<(Type<'db>, Type<'db>)>,
    /// A constraint between these two types holds when one of the branches
    /// does.
    pub forks: Vec<(Type<'db>, Type<'db>, Vec<Constraint<'db>>)>,
    /// A constraint between these two types needs an unchecked conversion.
    pub unchecked: Vec<(Type<'db>, Type<'db>)>,
    /// A constraint between these two types reduces to more bounds than a
    /// session incorporates at once.
    pub endless: Vec<(Type<'db>, Type<'db>)>,
    /// Pairs of upper bounds without a greatest lower bound.
    pub incompatible: Vec<(Type<'db>, Type<'db>)>,
    /// Two upper bounds, and the equalities they imply.
    pub implied: Vec<ImpliedEqualities<'db>>,
    /// The fresh type variable of a variable.
    pub fresh: Vec<(InferVarId, Type<'db>)>,
    /// The instantiations of the cycle a variable belongs to.
    pub cycles: Vec<(InferVarId, Vec<(InferVarId, Type<'db>)>)>,
    /// The type another is approximated to.
    pub approximated: Vec<(Type<'db>, Type<'db>)>,
    /// Variables whose bounds contradict each other at resolution.
    pub unresolvable: Vec<InferVarId>,
    /// The order variables are scheduled in, before all others.
    pub order: Vec<InferVarId>,
    /// Solves a variable from any of its bounds, whatever the step set.
    pub solved_by_any_step: bool,
    /// Incorporates the equality each fixation is, as K2 does.
    pub incorporates_fixations: bool,

    pub reduced: RefCell<Vec<Seen<'db>>>,
    pub resolved: RefCell<Vec<(InferVarId, StepSet)>>,
    pub fixations: RefCell<Vec<(InferVarId, Bound<'db>)>>,
    pub solved_checks: Cell<usize>,
}

fn answer<K: PartialEq, V: Clone>(script: &[(K, V)], key: &K) -> Option<V> {
    let (_, value) = script.iter().find(|(k, _)| k == key)?;
    Some(value.clone())
}

impl<'db> Scripted<'db> {
    /// The constraints reduced since the last call, in order.
    pub fn take_reduced(&self) -> Vec<Seen<'db>> {
        self.reduced.take()
    }

    fn structural(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        if let Some((.., branches)) = self
            .forks
            .iter()
            .find(|(lhs, rhs, _)| (*lhs, *rhs) == (c.lhs, c.rhs))
        {
            out.push_fork(ForkPoint {
                origin: c,
                branches: branches.clone(),
            });
            return true;
        }
        if self.endless.contains(&(c.lhs, c.rhs)) {
            for raw in 0..=STEP_LIMIT {
                let id = InferVarId::new(u32::MAX - raw);
                out.push_bound(id, Bound::lower(c.lhs, c.source));
            }
            return true;
        }
        let equal = c.rel == Rel::Equal;
        if let Some(id) = sess.var_of(db, c.lhs) {
            let kind = if equal {
                BoundKind::Equal
            } else {
                BoundKind::Upper
            };
            out.push_bound(
                id,
                Bound {
                    kind,
                    ty: c.rhs,
                    source: c.source,
                },
            );
            return true;
        }
        if let Some(id) = sess.var_of(db, c.rhs) {
            let kind = if equal {
                BoundKind::Equal
            } else {
                BoundKind::Lower
            };
            out.push_bound(
                id,
                Bound {
                    kind,
                    ty: c.lhs,
                    source: c.source,
                },
            );
            return true;
        }
        if let (TypeKind::Array(lhs), TypeKind::Array(rhs)) = (c.lhs.kind(db), c.rhs.kind(db)) {
            let elements = related(*lhs, Rel::Equal, *rhs, c.source);
            return lhs == rhs || self.structural(db, sess, elements, out);
        }
        c.lhs == c.rhs || !equal && self.subtypes.contains(&(c.lhs, c.rhs))
    }
}

impl<'db> InferencePolicy<'db> for Scripted<'db> {
    fn initial_bounds(
        &self,
        _db: &'db dyn Db,
        _var: &InferVar<'db>,
        _declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        Vec::new()
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        self.reduced.borrow_mut().push(seen(c));
        self.structural(db, sess, c, out)
    }

    fn reduce_with(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
        unchecked: &mut bool,
    ) -> bool {
        *unchecked = self.unchecked.contains(&(c.lhs, c.rhs));
        self.reduce(db, sess, c, out) || *unchecked
    }

    fn next_to_fix(
        &self,
        _db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        let open: Vec<InferVarId> = sess.open_vars().map(|v| v.id).collect();
        let first = self.order.iter().find(|id| open.contains(id));
        first.or(open.first()).map(|id| (*id, StepSet::Eq))
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        self.resolved.borrow_mut().push((var.id, steps));
        if self.unresolvable.contains(&var.id) {
            return Resolution::Failed;
        }
        let side = match steps {
            StepSet::Eq => BoundKind::Equal,
            StepSet::EqLower => BoundKind::Lower,
            StepSet::All => BoundKind::Upper,
        };
        var.bounds
            .all()
            .filter(|b| self.solved_by_any_step || b.kind == side)
            .find(|b| sess.is_ground(db, b.ty))
            .map_or(Resolution::NoBound, |b| Resolution::Solved(b.ty))
    }

    fn approximate(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        answer(&self.approximated, &t).unwrap_or(t)
    }

    fn upper_bounds_compatible(
        &self,
        _db: &'db dyn Db,
        _view: ClassViewKey<'db>,
        existing_uppers: &[Type<'db>],
        added: Type<'db>,
    ) -> bool {
        let clash = |a, b| self.incompatible.contains(&(a, b));
        !existing_uppers
            .iter()
            .any(|a| clash(*a, added) || clash(added, *a))
    }

    fn upper_bounds_imply(
        &self,
        _db: &'db dyn Db,
        _view: ClassViewKey<'db>,
        a: Type<'db>,
        b: Type<'db>,
    ) -> Vec<(Type<'db>, Type<'db>)> {
        let implied = self
            .implied
            .iter()
            .find(|(x, y, _)| (*x, *y) == (a, b) || (*x, *y) == (b, a));
        implied.map(|(.., pairs)| pairs.clone()).unwrap_or_default()
    }

    fn fresh_type_variable(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Type<'db>> {
        answer(&self.fresh, &var.id)
    }

    fn check_solved_bounds(&self, _db: &'db dyn Db, _sess: &mut InferenceSession<'db>) {
        self.solved_checks.set(self.solved_checks.get() + 1);
    }

    fn incorporate_fixation(
        &self,
        db: &'db dyn Db,
        sess: &mut InferenceSession<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) {
        self.fixations.borrow_mut().push((id, bound));
        if self.incorporates_fixations {
            sess.push_bound(id, bound);
            sess.incorporate(db, self);
        }
    }

    fn fresh_cycle_instantiations(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Vec<(InferVarId, Type<'db>)>> {
        answer(&self.cycles, &var.id)
    }
}
