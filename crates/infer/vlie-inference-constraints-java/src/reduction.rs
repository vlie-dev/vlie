// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reduction of one constraint to bounds (JLS §18.2).

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::constraints::{
    ReductionOptions, collect_type_variable_owners, has_unreadable_bounds, reduce_structural,
    reduce_var_bound,
};
use vlie_inference_constraints::{Constraint, InferencePolicy, InferenceSession, Reduced, Rel};
use vlie_salsa::Db;
use vlie_type_model::{Nullability, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::override_return::raw_unchecked_conversion;
use vlie_type_relations::subtype_checker::primitives::boxed_type;

const JAVA_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: false,
    strict_wildcard_containment: true,
    skip_nested_functional_return: true,
};

/// Reduces `c` into `out`, and sets `unchecked` when it holds only by
/// unchecked conversion to a type that isn't reifiable. Whether `c` can hold.
pub(crate) fn reduce<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
    unchecked: &mut bool,
) -> bool {
    // `Error` carries no information; constraining on it would let a
    // missing fact masquerade as a bound.
    if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
        return true;
    }
    // JLS 18.2.2-18.2.4: `‹S = S›`, `‹S <: S›` and `‹S → S›` reduce to
    // true.
    if c.lhs == c.rhs {
        return true;
    }

    let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

    // §18.2.2 / §18.5.1: the null type is compatible with every reference
    // type, so an argument `null` says nothing about a variable — javac
    // drops the constraint rather than recording the null type as a lower
    // bound. A ground `null` is still checked below: it must not convert
    // to a primitive.
    if !is_ground
        && matches!(c.lhs.kind(db), TypeKind::Never)
        && c.lhs.nullability(db) != Nullability::NotNull
    {
        return true;
    }

    // §18.2.2 bullets 2–3 (primitive boxing / unboxing) when non-ground.
    let c = if c.rel == Rel::Compatible && !is_ground {
        match (c.lhs.kind(db), c.rhs.kind(db)) {
            (TypeKind::Primitive(p), _) => Constraint {
                lhs: boxed_type(*p, db, sess.view),
                ..c
            },
            (_, TypeKind::Primitive(p)) => Constraint {
                rhs: boxed_type(*p, db, sess.view),
                rel: Rel::Equal,
                ..c
            },
            _ => c,
        }
    } else {
        c
    };

    // A Java lambda or method reference has no type of its own: against a
    // bare inference variable it is a poly expression with no target yet
    // (JLS 18.2.1, 18.5.2), so its function type bounds nothing, and the
    // variable takes what the rest of the system says. Checked before
    // `reduce_var_bound` (a `Function` lhs is never an inference variable).
    if matches!(c.lhs.kind(db), TypeKind::Function { .. }) && sess.var_of(db, c.rhs).is_some() {
        return true;
    }
    if reduce_var_bound(db, sess, c, out) {
        return true;
    }

    // Two function types under compatibility or incorporation subtyping
    // decompose through `reduce_structural` even when ground so their
    // input/return constraints run through Java compatibility and raw
    // unchecked-conversion tracking (e.g., `() -> List` against
    // `() -> List<String>`). Strict `Rel::Subtype` and `Rel::Equal` keep
    // ground strict subtyping semantics.
    let functions = matches!(
        (c.lhs.kind(db), c.rhs.kind(db)),
        (TypeKind::Function { .. }, TypeKind::Function { .. })
    );
    if is_ground && !(functions && permits_unchecked(c.rel)) {
        return reduce_ground(db, sess.view, c, unchecked);
    }

    // JLS §18.2.2 bullets 4–5 and incorporation (`IS_SUBTYPE`): a raw type
    // (or a type whose supertype/bound reaches `G` only raw) converts to a
    // parameterized `G<T1..Tn>` or array `G<T1..Tn>[]k` only by unchecked
    // conversion, yielding `true` with no bounds. Strict subtyping
    // (`Rel::Subtype`, §18.2.3) and equality (`Rel::Equal`, §18.2.4) reject
    // it.
    if let Some(holds) = by_unchecked_conversion(db, sess.view, c, unchecked) {
        return holds;
    }

    // Keep `Rel::Compatible` / `Rel::SubtypeUnchecked` intact for two
    // function types so `reduce_structural` preserves compatibility on
    // callback inputs/returns while keeping `Rel::Subtype` and `Rel::Equal`
    // strict.
    let c = if !functions && permits_unchecked(c.rel) {
        Constraint {
            rel: Rel::Subtype,
            ..c
        }
    } else {
        c
    };

    reduce_structural(policy, db, sess, c, JAVA_REDUCTION, out, unchecked)
}

/// Whether `rel` holds by unchecked conversion too: compatibility and
/// incorporation subtyping do, strict subtyping and equality don't.
fn permits_unchecked(rel: Rel) -> bool {
    matches!(rel, Rel::Compatible | Rel::SubtypeUnchecked)
}

/// Whether `c` holds when `c.lhs` becomes `c.rhs` by unchecked conversion
/// alone; `None` when it doesn't convert that way. A conversion to a type
/// that isn't reifiable sets `unchecked` (JLS 5.1.9).
fn by_unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    c: Constraint<'db>,
    unchecked: &mut bool,
) -> Option<bool> {
    if !raw_unchecked_conversion(db, view, c.lhs, c.rhs) {
        return None;
    }
    let permitted = permits_unchecked(c.rel);
    *unchecked |= permitted && !c.rhs.is_reifiable(db);
    Some(permitted)
}

/// Decides a constraint between two proper types, whose nullness Java
/// subtyping doesn't read at any depth (REQ-5850).
fn reduce_ground<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    c: Constraint<'db>,
    unchecked: &mut bool,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let (l, r) = (
        c.lhs.with_nullability_stripped(db),
        c.rhs.with_nullability_stripped(db),
    );
    // A proper Java constraint has no inference variables of this session.
    // Its declared variables stand for fixed, distinct types, including in
    // subtyping and compatibility (JLS 18.2.2–4, 4.10.2).
    let mut owners = rustc_hash::FxHashSet::default();
    collect_type_variable_owners(db, l, &mut owners);
    collect_type_variable_owners(db, r, &mut owners);
    let mut strict = SubtypeChecker::with_distinct_rigid(db, view, owners).strict();
    let holds = match c.rel {
        Rel::Subtype | Rel::SubtypeUnchecked => strict.is_subtype(l, r),
        Rel::Equal => strict.is_subtype(l, r) && strict.is_subtype(r, l),
        // §18.2.2: two proper types are compatible when `S` converts to `T`
        // in a loose invocation context — subtyping, widening, boxing,
        // unboxing, or unchecked conversion (JLS 5.1.9).
        Rel::Compatible => strict.is_assignable(l, r),
    };
    holds || by_unchecked_conversion(db, view, c, unchecked) == Some(true)
}
