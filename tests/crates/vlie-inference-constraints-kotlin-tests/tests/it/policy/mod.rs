// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the Kotlin policy makes of constraints and bounds: the bounds a
//! constraint reduces to, where it forks, and the type each variable gets.

mod boundary;
mod fixation;
mod forks;
mod ground;
mod incorporation;
mod nullable_variable;
mod only_input;
mod reduction;
mod resolution;
mod upper_bounds;
mod variance;

use crate::capture::{Call, Types};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{Constraint, InferencePolicy, Reduced, Rel, Resolution, StepSet};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{InferVarId, Type, TypeKind};

/// The classes most tests relate.
const CLASSES: &str = "
    open class Animal
    class Dog : Animal()
    class Cat : Animal()
    class Box<T>
    class Producer<out T>
    class Consumer<in T>
    class Pair<A, B>
    class Kennel : Box<Dog>()
    class Holder<U, V : Any>
";

/// Where the constraints of these tests come from.
const SOURCE: BoundSource = BoundSource::Argument(3);

/// The bounds a constraint reduces to, in order.
type Bounds<'db> = Vec<(InferVarId, Bound<'db>)>;

fn constraint<'db>(lhs: Type<'db>, rel: Rel, rhs: Type<'db>) -> Constraint<'db> {
    Constraint {
        lhs,
        rhs,
        rel,
        source: SOURCE,
    }
}

/// What `lhs rel rhs` reduces to, or `None` when it can't hold.
fn reduced<'db>(
    call: &Call<'db>,
    types: Types<'db>,
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
) -> Option<Reduced<'db>> {
    let mut out = Reduced::default();
    let c = constraint(lhs, rel, rhs);
    KotlinPolicy
        .reduce(types.db, &call.session, c, &mut out)
        .then_some(out)
}

/// The bounds `lhs rel rhs` reduces to without a fork point, or `None` when
/// it can't hold.
fn bounds<'db>(
    call: &Call<'db>,
    types: Types<'db>,
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
) -> Option<Bounds<'db>> {
    let out = reduced(call, types, lhs, rel, rhs)?;
    assert!(out.forks.is_empty(), "{lhs:?} {rel:?} {rhs:?}: {out:?}");
    Some(out.bounds)
}

fn above(ty: Type<'_>) -> Bound<'_> {
    Bound::lower(ty, SOURCE)
}

fn below(ty: Type<'_>) -> Bound<'_> {
    Bound::upper(ty, SOURCE)
}

fn same(ty: Type<'_>) -> Bound<'_> {
    Bound::equal(ty, SOURCE)
}

/// What the bounds of `var` resolve it to with the steps up to `steps`, or
/// `None` while they don't. Panics for bounds without a solution.
fn resolved<'db>(
    call: &Call<'db>,
    types: Types<'db>,
    var: InferVarId,
    steps: StepSet,
) -> Option<Type<'db>> {
    let state = call.session.var(var).expect("a variable of the session");
    match KotlinPolicy.resolve(types.db, &call.session, state, steps) {
        Resolution::Solved(ty) => Some(ty),
        Resolution::NoBound => None,
        Resolution::Failed => panic!("no type fits {:?}", state.bounds),
    }
}

impl<'db> Types<'db> {
    /// The declared type parameter `index` of the class `owner`.
    pub(crate) fn parameter(self, owner: &str, index: u16) -> Type<'db> {
        let owner = self.id(owner);
        self.non_null(TypeKind::TypeParam { owner, index })
    }

    /// `ty & Any`.
    pub(crate) fn definitely_non_null(self, ty: Type<'db>) -> Type<'db> {
        self.both(ty, self.builtin("Any"))
    }
}
