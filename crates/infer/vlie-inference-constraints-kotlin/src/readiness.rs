// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 variable fixation readiness (`VariableReadinessCalculator`).
//!
//! Ranks open Kotlin inference variables lexicographically across K2's
//! `TypeVariableFixationReadinessQuality` flags so variables with stronger,
//! independent, non-trivial call-site constraints fix before variables with
//! weaker or dependent constraints.

use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferVar, InferenceSession};

/// Lexicographic readiness of a Kotlin inference variable, following K2's
/// `VariableReadinessCalculator` (`TypeVariableFixationReadinessQuality`).
///
/// Field declaration order defines priority from highest to lowest (`true > false`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FixationReadiness {
    /// K2 `HAS_PROPER_CONSTRAINTS`: has a proper non-declared constraint, or
    /// a self-type-based declared upper bound.
    pub has_proper_constraints: bool,
    /// K2 `HAS_PROPER_NON_SELF_TYPE_BASED_CONSTRAINT`: has a proper
    /// non-declared constraint (not merely a self-type declared upper bound).
    pub has_proper_non_self_type_based: bool,
    /// K2 `HAS_NO_DEPENDENCIES_TO_OTHER_VARIABLES`: no compound bound mentions
    /// another open variable.
    pub has_no_dependencies_to_other_variables: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS`: has a proper non-declared
    /// constraint that is not a lower `Nothing`/`Nothing?` bound.
    pub has_proper_non_trivial_constraints: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS_OTHER_THAN_INCORPORATED_FROM_DECLARED_UPPER_BOUND`:
    /// has a proper non-trivial constraint whose source is neither a declared
    /// upper bound nor incorporated from one.
    pub has_proper_non_trivial_other_than_declared_upper: bool,
    /// K2 `REIFIED`: the type parameter is declared `reified`.
    pub reified: bool,
    /// K2 `HAS_PROPER_FLEXIBLE_LOWER_CONSTRAINT`: has a proper non-declared
    /// lower bound whose type is flexible (platform nullability).
    pub has_proper_flexible_lower_constraint: bool,
    /// K2 `HAS_PROPER_NON_ILT_CONSTRAINT`: has a proper non-declared
    /// constraint whose type does not contain an integer literal type.
    pub has_proper_non_ilt_constraint: bool,
    /// K2 `HAS_NO_EXPLICIT_LOWER_NOTHING_CONSTRAINT`: has no lower bound whose
    /// type constructor is `Nothing` (`Nothing` or `Nothing?`).
    pub has_no_explicit_lower_nothing_constraint: bool,
    /// K2 `HAS_PROPER_EQUALITY_CONSTRAINT`: has a proper non-declared equality
    /// bound.
    pub has_proper_equality_constraint: bool,
    /// K2 `HAS_PROPER_NON_NOTHING_NON_UPPER_CONSTRAINT`: has a proper
    /// non-declared lower or equality bound whose type constructor is not
    /// `Nothing` (`Nothing` or `Nothing?`).
    pub has_proper_non_nothing_non_upper_constraint: bool,
}

/// Computes K2's [`FixationReadiness`] for `var` within `sess`.
pub(super) fn fixation_readiness<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> FixationReadiness {
    let mut has_proper_arg = false;
    let mut has_dep = false;
    let mut has_proper_non_trivial = false;
    let mut has_proper_non_trivial_other_than_declared_upper = false;
    let mut has_proper_flexible_lower = false;
    let mut has_proper_non_ilt = false;
    let mut has_explicit_lower_nothing = false;
    let mut has_proper_equality = false;
    let mut has_proper_non_nothing_non_upper = false;

    for b in var.bounds.all() {
        let is_lower = b.kind == BoundKind::Lower;
        if is_lower && !has_explicit_lower_nothing && is_nothing_type(db, b.ty) {
            has_explicit_lower_nothing = true;
        }
        let is_ground = sess.is_ground(db, b.ty);
        if !is_ground {
            if !has_dep
                && !matches!(b.ty.kind(db), TypeKind::InferVar { .. })
                && mentions_other_open_var(db, sess, b.ty, var.id)
            {
                has_dep = true;
            }
            continue;
        }
        if b.source == BoundSource::DeclaredBound {
            continue;
        }
        has_proper_arg = true;
        let is_nothing = if !has_proper_non_trivial
            || !has_proper_non_trivial_other_than_declared_upper
            || (!has_proper_non_nothing_non_upper
                && matches!(b.kind, BoundKind::Lower | BoundKind::Equal))
        {
            is_nothing_type(db, b.ty)
        } else {
            false
        };
        if !has_proper_non_trivial && !(is_lower && is_nothing) {
            has_proper_non_trivial = true;
        }
        if !has_proper_non_trivial_other_than_declared_upper
            && b.source != BoundSource::IncorporatedFromDeclaredBound
            && !(is_lower && is_nothing)
            && !(b.kind == BoundKind::Upper && is_nullable_any(db, b.ty))
        {
            has_proper_non_trivial_other_than_declared_upper = true;
        }
        if is_lower && !has_proper_flexible_lower && is_flexible(db, b.ty) {
            has_proper_flexible_lower = true;
        }
        if !has_proper_non_ilt && !contains_integer_literal(db, b.ty) {
            has_proper_non_ilt = true;
        }
        if b.kind == BoundKind::Equal {
            has_proper_equality = true;
            if !has_proper_non_nothing_non_upper && !is_nothing {
                has_proper_non_nothing_non_upper = true;
            }
        } else if is_lower && !has_proper_non_nothing_non_upper && !is_nothing {
            has_proper_non_nothing_non_upper = true;
        }
    }

    let all_proper_self_type_based = !has_proper_arg && has_self_type_declared_bound(db, sess, var);

    FixationReadiness {
        has_proper_constraints: has_proper_arg || all_proper_self_type_based,
        has_proper_non_self_type_based: has_proper_arg,
        has_no_dependencies_to_other_variables: !has_dep,
        has_proper_non_trivial_constraints: has_proper_non_trivial,
        has_proper_non_trivial_other_than_declared_upper,
        reified: var.reified,
        has_proper_flexible_lower_constraint: has_proper_flexible_lower,
        has_proper_non_ilt_constraint: has_proper_non_ilt,
        has_no_explicit_lower_nothing_constraint: !has_explicit_lower_nothing,
        has_proper_equality_constraint: has_proper_equality,
        has_proper_non_nothing_non_upper_constraint: has_proper_non_nothing_non_upper,
    }
}

/// Whether `var` has a proper declared upper bound — used as a fallback in
/// `KotlinPolicy::next_to_fix` only when no open variable has any proper
/// non-declared constraint.
pub(super) fn has_proper_declared_upper_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    var.bounds
        .upper
        .iter()
        .any(|b| sess.is_ground(db, b.ty) && b.source == BoundSource::DeclaredBound)
}

/// Whether `ty` is `kotlin.Any?`.
fn is_nullable_any<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) == Nullability::Nullable
}

/// Whether `ty`'s type constructor is `kotlin.Nothing` (`Nothing` or `Nothing?`).
pub(super) fn is_nothing_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let mut ty = ty;
    while let TypeKind::Flexible { upper, .. } = ty.kind(db) {
        ty = *upper;
    }
    matches!(ty.kind(db), TypeKind::Never) || ty.is_bare(db, WellKnownType::KotlinNothing)
}

/// Whether `ty` is a flexible (Java platform) type.
fn is_flexible<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(ty.kind(db), TypeKind::Flexible { .. }) || ty.nullability(db) == Nullability::Unknown
}

/// Whether `ty` is or contains an [`TypeKind::IntegerLiteral`].
pub(super) fn contains_integer_literal<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::IntegerLiteral(_) => return true,
        TypeKind::Applied { args, outer, .. } if args.is_empty() && outer.is_none() => {
            return false;
        }
        TypeKind::Applied { .. }
        | TypeKind::Array(_)
        | TypeKind::Function { .. }
        | TypeKind::Intersection(_)
        | TypeKind::Flexible { .. }
        | TypeKind::Captured { .. } => {}
        _ => return false,
    }
    let mut work = vec![ty];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(current) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::IntegerLiteral(_) => return true,
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
            _ => {}
        }
    }
    false
}

/// Whether `var` has a declared upper bound whose class declares a recursive
/// type parameter (such as `interface Self<S : Self<S>>` or `Enum<E : Enum<E>>`),
/// mentioning no other open variable — matching K2's
/// `isProperSelfTypeConstraint` (`hasRecursiveTypeParametersWithGivenSelfType`).
/// A non-recursive generic class such as `Comparable<T>` does not qualify.
fn has_self_type_declared_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    var.bounds.upper.iter().any(|b| {
        b.source == BoundSource::DeclaredBound
            && !mentions_other_open_var(db, sess, b.ty, var.id)
            && (crate::recursive_receiver_capture(db, b.ty)
                || class_has_recursive_type_param(db, sess.view, b.ty))
    })
}

/// Whether `ty` is an applied class type whose declaration has a type parameter
/// bounded by that class itself (e.g., `Self<S : Self<S>>`, `Enum<E : Enum<E>>`).
fn class_has_recursive_type_param<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    let count = vlie_hir_queries::class_type_params(db, view, *base).len();
    (0..count).any(|index| {
        let Ok(index) = u16::try_from(index) else {
            return false;
        };
        vlie_type_hierarchy::declared_bounds::type_param_bound_classes(db, view, *base, index)
            .iter()
            .any(|bound| bound == base || bound.fqn(db) == base.fqn(db))
    })
}

/// Whether `ty` mentions an open variable of `sess` other than `self_id`.
fn mentions_other_open_var<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    ty: Type<'db>,
    self_id: InferVarId,
) -> bool {
    sess.vars_in(db, ty)
        .into_iter()
        .any(|other| other != self_id && sess.var(other).is_some_and(|v| v.instantiation.is_none()))
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_type_model::{InferVarFlavour, IntegerConstant, TypeArg};

    use super::*;
    use crate::KotlinPolicy;
    use vlie_inference_constraints::bounds::{Bound, BoundSource};
    use vlie_inference_constraints::{InferencePolicy, InferenceSession};

    fn named<'db>(db: &'db dyn Db, name: &str, nullability: Nullability) -> Type<'db> {
        let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]));
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            },
            nullability,
        )
    }

    fn generic<'db>(db: &'db dyn Db, name: &str, arg: Type<'db>) -> Type<'db> {
        let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]));
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([TypeArg::Invariant(arg)]),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    fn next_var<'db>(db: &'db dyn Db, sess: &mut InferenceSession<'db>) -> InferVarId {
        sess.incorporate(db, &KotlinPolicy);
        KotlinPolicy
            .next_to_fix(db, sess)
            .expect("at least one open variable exists")
            .0
    }

    /// K2's `VariableReadinessCalculator` ranks each readiness quality
    /// lexicographically and breaks ties by declaration order (earlier wins).
    /// Every pair puts the lower-readiness variable first so declaration order
    /// alone cannot satisfy the assertion.
    #[test]
    fn fixation_readiness_follows_k2_priority_order_and_breaks_ties_by_declaration_order() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let foo = named(db, "Foo", Nullability::NotNull);
        let foo_flexible = named(db, "Foo", Nullability::Unknown);
        let bar = named(db, "Bar", Nullability::NotNull);
        let null_ty = Type::null_type(db);
        let ilt = Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: false,
            }),
            Nullability::NotNull,
        );
        let new_session = || {
            let mut s = InferenceSession::new(view);
            s.nullable_occurrences = true;
            let a = s.new_var(InferVarFlavour::Invocation);
            let b = s.new_var(InferVarFlavour::Invocation);
            (s, a, b)
        };

        // 1. Proper non-declared constraint beats declared-only upper bound.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::upper(foo, BoundSource::DeclaredBound));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "proper non-declared beats declared"
        );

        // 2. Proper non-declared constraint beats recursive self-type declared
        //    bound (`interface SelfType<S : SelfType<S>>`); recursive self-type
        //    declared bound beats wholly unbounded, whereas a non-recursive
        //    generic bound (`interface Comp<T>`, like `Comparable<T>`) does not
        //    qualify as a self-type constraint.
        let mut self_db = TestDb::new();
        self_db.add_kotlin("interface SelfType<S : SelfType<S>>\ninterface Comp<T>");
        self_db.seal_workspace();
        let sdb = self_db.db();
        let lookup = |name: &str| {
            vlie_declaration_index::workspace_type_index(sdb)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let applied_arg = |base, arg| {
            Type::new(
                sdb,
                TypeKind::Applied {
                    base,
                    args: Box::new([arg]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let self_id = lookup("SelfType");
        let comp_id = lookup("Comp");
        let sbar = named(sdb, "Bar", Nullability::NotNull);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let self_bound = applied_arg(self_id, TypeArg::Invariant(sess.var_type(sdb, a)));
        sess.push_bound(a, Bound::upper(self_bound, BoundSource::DeclaredBound));
        sess.push_bound(b, Bound::upper(sbar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(sdb, &mut sess),
            b,
            "proper arg beats self-type bound"
        );

        // Positive recursive self-type bound (`B : SelfType<B>`, non-ground so
        // the declared-upper-bound fallback cannot select it).
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let self_bound = applied_arg(self_id, TypeArg::Invariant(sess.var_type(sdb, b)));
        sess.push_bound(b, Bound::upper(self_bound, BoundSource::DeclaredBound));
        sess.incorporate(sdb, &KotlinPolicy);
        assert!(
            fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
            "recursive self-type bound sets HAS_PROPER_CONSTRAINTS"
        );
        assert!(
            !has_proper_declared_upper_bound(sdb, &sess, sess.var(b).expect("b")),
            "non-ground SelfType<B> must not rely on the ground declared-upper-bound fallback"
        );
        assert_eq!(
            KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
            b,
            "recursive self-type bound beats unbounded"
        );

        // Star-projected recursive self-type bound (`B : SelfType<*>`) also
        // qualifies on quality 1 itself, not merely via the fallback.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let self_bound = applied_arg(self_id, TypeArg::Star);
        sess.push_bound(b, Bound::upper(self_bound, BoundSource::DeclaredBound));
        sess.incorporate(sdb, &KotlinPolicy);
        assert!(
            fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
            "star-projected recursive self-type bound sets HAS_PROPER_CONSTRAINTS"
        );
        assert_eq!(
            KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
            b,
            "star-projected recursive self-type bound beats unbounded"
        );

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let comp_bound = applied_arg(comp_id, TypeArg::Invariant(sess.var_type(sdb, b)));
        sess.push_bound(b, Bound::upper(comp_bound, BoundSource::DeclaredBound));
        sess.incorporate(sdb, &KotlinPolicy);
        assert!(
            !fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
            "non-recursive generic bound (like Comparable<T>) must not set HAS_PROPER_CONSTRAINTS"
        );
        assert_eq!(
            KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
            a,
            "non-recursive generic bound (like Comparable<T>) is not a self-type constraint"
        );

        // 3. No compound dependency on another open variable beats one with a
        //    compound dependency (`Box<β> <: α` postpones `α` until `β` fixes).
        let (mut sess, a, b) = new_session();
        let box_b = generic(db, "Box", sess.var_type(db, b));
        sess.push_bound(a, Bound::lower(box_b, BoundSource::Argument(0)));
        sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(1)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "independent variable beats dependent"
        );

        // 4. Non-trivial proper constraint beats trivial lower `Nothing?`.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "non-trivial beats lower Nothing?"
        );

        // 5. Direct call-site constraint beats one incorporated from a declared
        //    upper bound.
        let (mut sess, a, b) = new_session();
        sess.push_bound(
            a,
            Bound::equal(foo, BoundSource::IncorporatedFromDeclaredBound),
        );
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "direct call constraint beats declared-upper-incorporated"
        );

        // 6. Reified type parameter beats non-reified when both have direct
        //    proper non-trivial constraints.
        let (mut sess, a, b) = new_session();
        sess.mark_reified(b);
        sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(next_var(db, &mut sess), b, "reified beats non-reified");

        // 7. Flexible (platform) lower bound beats non-flexible lower bound.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::lower(foo_flexible, BoundSource::Argument(1)));
        assert_eq!(next_var(db, &mut sess), b, "flexible lower beats rigid");

        // 8. Non-ILT constraint beats ILT-only constraint.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::lower(ilt, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(next_var(db, &mut sess), b, "non-ILT beats ILT-only");

        // 9. No explicit lower `Nothing`/`Nothing?` beats having one alongside
        //    another proper bound.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
        sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(1)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "no lower Nothing? beats lower Nothing?"
        );

        // 10. Proper equality beats proper lower.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::equal(bar, BoundSource::Argument(1)));
        assert_eq!(next_var(db, &mut sess), b, "equality beats lower");

        // 11. Proper non-Nothing lower beats proper non-declared upper (KT-41934).
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::upper(foo, BoundSource::ExpectedType));
        sess.push_bound(b, Bound::lower(bar, BoundSource::Argument(0)));
        assert_eq!(next_var(db, &mut sess), b, "lower beats upper");

        // 12. Ties break in favor of the earlier variable in declaration order.
        let (mut sess, a, b) = new_session();
        sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::lower(bar, BoundSource::Argument(1)));
        assert_eq!(next_var(db, &mut sess), a, "tie goes to declaration order");
    }

    /// The declared-upper-bound fallback applies ONLY when no open variable has
    /// a proper non-declared constraint: when variables tie with proper
    /// arguments, declaration order wins even if a later variable carries a
    /// declared upper bound (`fun <A, B : Animal> pair(a: A, b: B)`).
    #[test]
    fn declared_upper_bound_fallback_applies_only_when_no_variable_has_proper_constraints() {
        let mut db = TestDb::new();
        db.add_kotlin("class Foo\nopen class Animal\nclass Dog : Animal()");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let lookup = |name: &str| {
            let base = vlie_declaration_index::workspace_type_index(db)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture");
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::default(),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let foo = lookup("Foo");
        let animal = lookup("Animal");
        let dog = lookup("Dog");

        // Tie with proper arguments: earlier unbounded `a` must beat later
        // declared-bounded `b` (declaration order, not declared-bound tiebreak).
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
        sess.push_bound(b, Bound::lower(dog, BoundSource::Argument(1)));
        assert_eq!(
            next_var(db, &mut sess),
            a,
            "declared bound must not override declaration order when proper constraints exist"
        );
        assert!(!sess.inconsistent);

        // Fallback with NO proper non-declared constraints: later declared-
        // bounded `b` beats earlier wholly unbounded `a`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
        assert_eq!(
            next_var(db, &mut sess),
            b,
            "declared-upper-bound fallback prefers declared-bounded over wholly unbounded"
        );

        // Fallback tie: two declared-bounded variables with no proper
        // non-declared constraints break ties by declaration order.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.push_bound(a, Bound::upper(foo, BoundSource::DeclaredBound));
        sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
        assert_eq!(
            next_var(db, &mut sess),
            a,
            "declared-upper-bound fallback ties go to declaration order"
        );

        // Quality 5: a trivial `lower Nothing?` (`null`) bound must not
        // falsely satisfy `has_proper_non_trivial_other_than_declared_upper`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let v = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(
            v,
            Bound::lower(Type::null_type(db), BoundSource::Argument(0)),
        );
        sess.incorporate(db, &KotlinPolicy);
        let readiness = fixation_readiness(db, &sess, sess.var(v).unwrap());
        assert!(
            !readiness.has_proper_non_trivial_other_than_declared_upper,
            "lower Nothing? must not satisfy quality 5"
        );

        // DAG memoization: a depth-28 diamond DAG with no integer literal
        // terminates immediately instead of taking O(2^28) steps.
        let pair_id = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Pair"]));
        let mut dag = animal;
        for _ in 0..28 {
            dag = Type::new(
                db,
                TypeKind::Applied {
                    base: pair_id,
                    args: Box::new([TypeArg::Invariant(dag), TypeArg::Invariant(dag)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
        }
        assert!(!contains_integer_literal(db, dag));
    }

    #[test]
    fn quality_5_ignores_trivial_nothing_after_incorporated_declared_bound() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let foo = named(db, "Foo", Nullability::NotNull);
        let bar = named(db, "Bar", Nullability::NotNull);
        let null_ty = Type::null_type(db);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let a = sess.new_var(InferVarFlavour::Invocation);
        let b = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(
            a,
            Bound::equal(foo, BoundSource::IncorporatedFromDeclaredBound),
        );
        sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
        sess.incorporate(db, &KotlinPolicy);

        let readiness_a = fixation_readiness(db, &sess, sess.var(a).unwrap());
        assert!(
            !readiness_a.has_proper_non_trivial_other_than_declared_upper,
            "trivial Nothing? lower bound must not satisfy quality 5 after IncorporatedFromDeclaredBound"
        );
        assert_eq!(
            KotlinPolicy.next_to_fix(db, &sess).expect("open").0,
            b,
            "direct ExpectedType on b must beat IncorporatedFromDeclaredBound + Nothing? on a"
        );
    }
}
