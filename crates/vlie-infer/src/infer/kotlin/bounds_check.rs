// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-solve declared-bound verification for Kotlin inference sessions
//! (`REQ-6055`).

use vlie_salsa::{Db, WellKnownType};
use vlie_types::{InferVarId, Type, TypeKind};

use super::super::bounds::{BoundKind, BoundSource};
use super::super::{Constraint, InferenceSession, Rel};
use super::{has_unreadable_bounds, reduce_ground_kotlin};

/// Verifies each variable's solved approximated instantiation (or concrete
/// call-site bounds when incorporation stopped early on a declared-bound
/// failure) against its concrete resolved declared upper bounds after full
/// Kotlin completion, recording each distinct violating type parameter at
/// most once (`K10005`, `REQ-6055`).
pub(super) fn check_solved_bounds<'db>(db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
    if !sess.inconsistent {
        let mut violations: Vec<(InferVarId, Constraint<'db>)> = Vec::new();
        for var in sess.vars() {
            let Some(inst) = var.instantiation else {
                continue;
            };
            let solved = sess.substitute(db, inst);
            if contains_unresolved_type(db, solved)
                || !sess.is_ground(db, solved)
                || has_unreadable_bounds(db, solved)
            {
                continue;
            }
            for bound in &var.bounds.upper {
                if !bound.source.is_from_declared_bound() {
                    continue;
                }
                let expected = sess.substitute(db, bound.ty);
                if contains_unresolved_type(db, expected)
                    || !sess.is_ground(db, expected)
                    || has_unreadable_bounds(db, expected)
                {
                    continue;
                }
                let check = Constraint {
                    lhs: solved,
                    rhs: expected,
                    rel: Rel::Subtype,
                    source: BoundSource::DeclaredBound,
                };
                if !reduce_ground_kotlin(db, sess.view, check) {
                    violations.push((var.id, check));
                    break;
                }
            }
        }
        if !violations.is_empty() {
            sess.inconsistent = true;
            for (id, check) in violations {
                sess.record_declared_bound_violation(id);
                sess.failure.get_or_insert(check);
            }
        }
        return;
    }

    if !sess
        .failure
        .is_some_and(|c| c.source.is_from_declared_bound())
    {
        return;
    }

    // Incorporation halts on the first declared-bound contradiction. Inspect
    // remaining variables whose concrete non-declared lower/equal bounds (in
    // their bound sets or still queued) violate a concrete declared upper
    // bound so each distinct violating parameter is recorded once (`REQ-6055`).
    let mut extra_violations: Vec<InferVarId> = Vec::new();
    for var in sess.vars() {
        if sess.declared_bound_violations.contains(&var.id) {
            continue;
        }
        let mut candidates: Vec<Type<'db>> = Vec::new();
        if let Some(inst) = var.instantiation {
            candidates.push(sess.substitute(db, inst));
        }
        for b in var.bounds.equal.iter().chain(&var.bounds.lower) {
            if !b.source.is_from_declared_bound() {
                candidates.push(sess.substitute(db, b.ty));
            }
        }
        let mut declared_uppers: Vec<Type<'db>> = var
            .bounds
            .upper
            .iter()
            .filter(|b| b.source.is_from_declared_bound())
            .map(|b| sess.substitute(db, b.ty))
            .collect();
        for b in sess.queued_bounds_for(var.id) {
            match b.kind {
                BoundKind::Equal | BoundKind::Lower if !b.source.is_from_declared_bound() => {
                    candidates.push(sess.substitute(db, b.ty));
                }
                BoundKind::Upper if b.source.is_from_declared_bound() => {
                    declared_uppers.push(sess.substitute(db, b.ty));
                }
                _ => {}
            }
        }
        let mut violated = false;
        for &candidate in &candidates {
            if contains_unresolved_type(db, candidate)
                || !sess.is_ground(db, candidate)
                || has_unreadable_bounds(db, candidate)
            {
                continue;
            }
            for &expected in &declared_uppers {
                if contains_unresolved_type(db, expected)
                    || !sess.is_ground(db, expected)
                    || has_unreadable_bounds(db, expected)
                {
                    continue;
                }
                let check = Constraint {
                    lhs: candidate,
                    rhs: expected,
                    rel: Rel::Subtype,
                    source: BoundSource::DeclaredBound,
                };
                if !reduce_ground_kotlin(db, sess.view, check) {
                    violated = true;
                    break;
                }
            }
            if violated {
                break;
            }
        }
        if violated {
            extra_violations.push(var.id);
        }
    }
    for id in extra_violations {
        sess.record_declared_bound_violation(id);
    }
}

/// Whether `ty` is or contains [`TypeKind::Error`] or an unresolved user class
/// (`DeclOrigin::Error`), excluding synthetic Kotlin builtins such as
/// `kotlin.Any` and `kotlin.Nothing` that carry no `.class` file of their own.
pub(crate) fn contains_unresolved_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return false;
    }
    let mut visited = rustc_hash::FxHashSet::default();
    let mut work = vec![ty];
    while let Some(current) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !current.has_error(db) || !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, args, outer } => {
                let fqn = base.fqn(db);
                let is_kotlin_builtin = fqn.package.as_str() == "kotlin"
                    && fqn.class_path.len() == 1
                    && vlie_def::kotlin_builtin_type_id(db, fqn.class_path[0].as_str())
                        == Some(*base);
                if matches!(base.origin(db), vlie_salsa::DeclOrigin::Error)
                    && !base.is(db, WellKnownType::KotlinAny)
                    && !base.is(db, WellKnownType::KotlinNothing)
                    && !base.is(db, WellKnownType::JavaLangObject)
                    && !is_kotlin_builtin
                {
                    return true;
                }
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
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::TestDb;
    use vlie_types::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use super::super::super::bounds::{Bound, BoundSource};
    use super::super::super::{CompletionMode, InferenceSession, KotlinCompletionMode};
    use super::super::KotlinPolicy;

    fn applied<'db>(
        db: &'db dyn vlie_salsa::Db,
        base: vlie_salsa::TypeId<'db>,
        args: Vec<TypeArg<'db>>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    fn captured<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
        upper: Type<'db>,
        lower: Option<Type<'db>>,
        nullability: Nullability,
        arg_slot: u16,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site: CaptureSite::Argument(arg_slot),
                siblings: Box::default(),
            },
            nullability,
        )
    }

    /// Post-solve declared-bound checking records each distinct violating type
    /// parameter at most once (`REQ-6055`), catches recursive `Self<T>` LUB
    /// violations, respects all-nullable vs mixed multi-bound intersections
    /// against `T : Any`, and skips unresolved bounds.
    #[test]
    fn solved_approximated_argument_violating_declared_bound_is_flagged_as_declared_bound() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "interface Self<out S>
             class A : Self<A>
             class B : Self<B>
             interface I1
             interface I2
             class Rock
             class Box<T>",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let lookup = |name: &str| {
            vlie_def::workspace_type_index(db)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let self_id = lookup("Self");
        let a_ty = applied(db, lookup("A"), vec![]);
        let b_ty = applied(db, lookup("B"), vec![]);
        let i1 = applied(db, lookup("I1"), vec![]);
        let i2 = applied(db, lookup("I2"), vec![]);
        let i1_n = Type::new(db, i1.kind(db).clone(), Nullability::Nullable);
        let i2_n = Type::new(db, i2.kind(db).clone(), Nullability::Nullable);
        let any = crate::kotlin_view::builtin(db, view, "Any");
        let rock = applied(db, lookup("Rock"), vec![]);
        let box_id = lookup("Box");

        // 1. Recursive `Self<T>` LUB violation -> 1 violation recorded.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        let self_t = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, t))]);
        sess.push_bound(t, Bound::upper(self_t, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(a_ty, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::lower(b_ty, BoundSource::Argument(1)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(sess.inconsistent);
        assert_eq!(sess.declared_bound_violations, vec![t]);

        // 2. One type parameter with two violated `where` bounds (`T : I1, T : I2`)
        //    records at most one violation for `t`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(t, Bound::upper(i1, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::upper(i2, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(rock, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(sess.inconsistent);
        assert_eq!(sess.declared_bound_violations, vec![t]);

        // 3. Two distinct violating parameters (both post-solve `Self` and
        //    incorporation-time `<A : I1, B : I2>`) record BOTH distinct variables.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let x = sess.new_var(InferVarFlavour::Invocation);
        let y = sess.new_var(InferVarFlavour::Invocation);
        let self_x = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, x))]);
        let self_y = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, y))]);
        sess.push_bound(x, Bound::upper(self_x, BoundSource::DeclaredBound));
        sess.push_bound(y, Bound::upper(self_y, BoundSource::DeclaredBound));
        sess.push_bound(x, Bound::lower(a_ty, BoundSource::Argument(0)));
        sess.push_bound(x, Bound::lower(b_ty, BoundSource::Argument(1)));
        sess.push_bound(y, Bound::lower(a_ty, BoundSource::Argument(2)));
        sess.push_bound(y, Bound::lower(b_ty, BoundSource::Argument(3)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(sess.inconsistent);
        assert_eq!(sess.declared_bound_violations, vec![x, y]);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let a = sess.new_var(InferVarFlavour::Invocation);
        let b = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(a, Bound::upper(i1, BoundSource::DeclaredBound));
        sess.push_bound(b, Bound::upper(i2, BoundSource::DeclaredBound));
        sess.push_bound(a, Bound::lower(rock, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::lower(rock, BoundSource::Argument(1)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(sess.inconsistent);
        assert_eq!(sess.declared_bound_violations.len(), 2);
        assert!(sess.declared_bound_violations.contains(&a));
        assert!(sess.declared_bound_violations.contains(&b));

        // 4. All-nullable intersection capture (`(I1? & I2?)?`) violates `T : Any`,
        //    whereas mixed (`I1? & I2`) satisfies `T : Any`.
        let all_null_inter = Type::new(
            db,
            TypeKind::Intersection(Box::new([i1_n, i2_n])),
            Nullability::Nullable,
        );
        let mixed_inter = Type::new(
            db,
            TypeKind::Intersection(Box::new([i1_n, i2])),
            Nullability::NotNull,
        );
        let cap_all_null = captured(db, box_id, 0, all_null_inter, None, Nullability::NotNull, 0);
        let cap_mixed = captured(db, box_id, 0, mixed_inter, None, Nullability::NotNull, 1);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(t, Bound::upper(any, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(cap_all_null, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(
            sess.inconsistent,
            "all-nullable (I1? & I2?)? violates T : Any"
        );
        assert_eq!(sess.declared_bound_violations, vec![t]);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(t, Bound::upper(any, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(cap_mixed, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "mixed (I1? & I2) satisfies T : Any");

        // 5. Unknown/error declared bound is skipped without spurious violation.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(
            t,
            Bound::upper(Type::new_error(db), BoundSource::DeclaredBound),
        );
        sess.push_bound(t, Bound::lower(rock, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent);
        assert!(sess.declared_bound_violations.is_empty());
    }

    #[test]
    fn contains_unresolved_type_handles_depth_28_diamond_dag() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin("class Pair<A, B>");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let pair_id = vlie_def::workspace_type_index(db)
            .lookup("", "Pair")
            .first()
            .copied()
            .expect("Pair declared");
        let any = crate::kotlin_view::builtin(db, view, "Any");

        let mut dag = any;
        for _ in 0..28 {
            dag = applied(
                db,
                pair_id,
                vec![TypeArg::Invariant(dag), TypeArg::Invariant(dag)],
            );
        }
        assert!(
            !super::contains_unresolved_type(db, dag),
            "depth-28 diamond DAG of kotlin.Any must not be flagged unresolved"
        );

        let mut err_dag = Type::new_error(db);
        for _ in 0..28 {
            err_dag = applied(
                db,
                pair_id,
                vec![TypeArg::Invariant(err_dag), TypeArg::Invariant(err_dag)],
            );
        }
        assert!(super::contains_unresolved_type(db, err_dag));
    }
}
