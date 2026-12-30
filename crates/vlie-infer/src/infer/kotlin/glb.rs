// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Order-independent greatest lower bound (intersection) for Kotlin upper
//! bounds.
//!
//! Computes a canonical meet over proper upper bounds: flattens nested
//! intersections (keeping definitely non-null `T & Any` intact), normalizes
//! component nullabilities to the meet nullability (`NotNull < Unknown <
//! Nullable`) so `I1?` intersected with `I2` yields non-null `I1 & I2` (a
//! subtype of non-null `I1`), and sorts candidates by a deterministic
//! structural key before minimizing so both equivalent-bound selection and
//! intersection component order are independent of arrival order (`REQ-2403`).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::kotlin_view;
use crate::subtype_checker::SubtypeChecker;

use super::super::constraints::collect_type_variable_owners;

/// Greatest lower bound (canonical minimal intersection) of Kotlin upper
/// bounds.
pub(crate) fn resolve_upper_glb<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    if uppers.len() == 1 {
        return uppers[0];
    }

    let flattened = flatten_upper_bounds(db, uppers);
    let meet = meet_nullability(db, view, &flattened);

    let mut candidates: Vec<Type<'db>> = flattened
        .into_iter()
        .map(|ty| normalize_component_nullability(db, view, ty, meet))
        .collect();
    // Sort by a stable structural key before minimizing so equivalent bounds
    // always keep the same canonical representative and incomparable bounds
    // form identically ordered intersections regardless of arrival order.
    let mut keyed: Vec<(String, Type<'db>)> = candidates
        .drain(..)
        .map(|ty| (super::super::constraints::canonical_type_key(db, ty), ty))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.1 == b.1);

    let mut owners = FxHashSet::default();
    for &(_, ty) in &keyed {
        collect_type_variable_owners(db, ty, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for (_, candidate) in keyed {
        db.unwind_if_revision_cancelled();
        if minimal
            .iter()
            .any(|&kept| checker.is_subtype(kept, candidate))
        {
            continue;
        }
        minimal.retain(|&kept| !checker.is_subtype(candidate, kept));
        minimal.push(candidate);
    }

    match minimal.as_slice() {
        [] => uppers
            .first()
            .copied()
            .unwrap_or_else(|| Type::new_error(db)),
        [only] => *only,
        _ => Type::new(
            db,
            TypeKind::Intersection(minimal.into_boxed_slice()),
            meet.top_nullability(),
        ),
    }
}

/// Whether `ty` is Kotlin's definitely non-null intersection `T & Any`.
pub(super) fn is_definitely_non_null<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return false;
    };
    matches!(
        &**parts,
        [inner, any]
            if any.is_bare(db, WellKnownType::KotlinAny)
                && matches!(inner.kind(db), TypeKind::TypeParam { .. })
    )
}

/// Flattens nested intersection upper bounds iteratively while preserving
/// definitely non-null `T & Any` intersections intact.
fn flatten_upper_bounds<'db>(db: &'db dyn Db, uppers: &[Type<'db>]) -> Vec<Type<'db>> {
    let mut out = Vec::with_capacity(uppers.len());
    let mut work: Vec<Type<'db>> = uppers.iter().rev().copied().collect();
    let mut seen_intersections = FxHashSet::default();
    while let Some(cur) = work.pop() {
        db.unwind_if_revision_cancelled();
        if let TypeKind::Intersection(parts) = cur.kind(db)
            && !is_definitely_non_null(db, cur)
        {
            if !seen_intersections.insert(cur) {
                continue;
            }
            let outer_null = cur.nullability(db);
            for &part in parts.iter().rev() {
                let lifted = match outer_null {
                    Nullability::Nullable => part.or_null(db),
                    Nullability::Unknown if part.nullability(db) == Nullability::NotNull => {
                        part.with_top_nullability(db, Nullability::Unknown)
                    }
                    _ => part,
                };
                work.push(lifted);
            }
        } else {
            out.push(cur);
        }
    }
    out
}

/// Nullability strength of an upper-bound intersection meet.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum MeetNullability {
    /// At least one component definitely excludes `null`; every component is
    /// tightened to non-null (`T & Any` for unbounded type parameters).
    DefinitelyNotNull,
    /// No component definitely excludes `null`, no platform bound appears, and
    /// at least one component is an unbounded `NotNull` type parameter (`T`).
    /// Top-level intersection stays `NotNull` (`T & U`, not `(T & U)?`), but
    /// unbounded type-parameter components are not forced into `T & Any`.
    UnboundedNotNull,
    /// No component excludes `null` and at least one platform bound appears.
    Unknown,
    /// Every component is explicitly `Nullable`.
    Nullable,
}

impl MeetNullability {
    fn top_nullability(self) -> Nullability {
        match self {
            Self::DefinitelyNotNull | Self::UnboundedNotNull => Nullability::NotNull,
            Self::Unknown => Nullability::Unknown,
            Self::Nullable => Nullability::Nullable,
        }
    }
}

/// Meet nullability of upper bounds: `DefinitelyNotNull < UnboundedNotNull <
/// Unknown < Nullable`.
fn meet_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    components: &[Type<'db>],
) -> MeetNullability {
    let mut has_unknown = false;
    let mut all_explicitly_nullable = true;
    for &ty in components {
        match ty.nullability(db) {
            Nullability::NotNull if !kotlin_view::holds_null(db, view, ty) => {
                return MeetNullability::DefinitelyNotNull;
            }
            Nullability::NotNull => {
                all_explicitly_nullable = false;
            }
            Nullability::Unknown => {
                has_unknown = true;
                all_explicitly_nullable = false;
            }
            Nullability::Nullable => {}
        }
    }
    if has_unknown {
        MeetNullability::Unknown
    } else if all_explicitly_nullable {
        MeetNullability::Nullable
    } else {
        MeetNullability::UnboundedNotNull
    }
}

/// Tightens `ty`'s nullability to `meet` so every component of a
/// definitely-non-null or platform intersection proves the corresponding
/// supertype in `SubtypeChecker`, without turning unbounded `T & U` into
/// `(T & Any) & (U & Any)`.
fn normalize_component_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    meet: MeetNullability,
) -> Type<'db> {
    match meet {
        MeetNullability::DefinitelyNotNull => {
            if ty.nullability(db) != Nullability::NotNull || kotlin_view::holds_null(db, view, ty) {
                kotlin_view::non_null(db, view, ty)
            } else {
                ty
            }
        }
        MeetNullability::Unknown => {
            if ty.nullability(db) == Nullability::Nullable {
                ty.with_top_nullability(db, Nullability::Unknown)
            } else {
                ty
            }
        }
        MeetNullability::UnboundedNotNull | MeetNullability::Nullable => ty,
    }
}

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use crate::TypePrinter;
    use crate::subtype_checker::SubtypeChecker;

    use super::super::super::bounds::{Bound, BoundSource};
    use super::super::super::{CompletionMode, InferenceSession, KotlinCompletionMode};
    use super::super::KotlinPolicy;
    use super::resolve_upper_glb;

    fn applied<'db>(
        db: &'db dyn vlie_salsa::Db,
        base: TypeId<'db>,
        args: Vec<TypeArg<'db>>,
        nullability: Nullability,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            nullability,
        )
    }

    /// `resolve_upper_glb` is canonical and independent of arrival order for
    /// incomparable bounds, mutually subtype-compatible bounds, and mixed
    /// nullable / platform / non-null upper bounds, normalizing component
    /// nullability so `I1? & I2` proves subtype of non-null `I1`.
    #[test]
    fn upper_glb_is_canonical_across_permutations_and_normalizes_meet_nullability() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "interface I1
             interface I2
             interface I3
             class Consumer<in T>",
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
        let i1_id = lookup("I1");
        let i2_id = lookup("I2");
        let i3_id = lookup("I3");
        let consumer = lookup("Consumer");

        let i1 = applied(db, i1_id, vec![], Nullability::NotNull);
        let i1_null = applied(db, i1_id, vec![], Nullability::Nullable);
        let i1_plat = applied(db, i1_id, vec![], Nullability::Unknown);
        let i2 = applied(db, i2_id, vec![], Nullability::NotNull);
        let i2_null = applied(db, i2_id, vec![], Nullability::Nullable);
        let i2_plat = applied(db, i2_id, vec![], Nullability::Unknown);
        let i3 = applied(db, i3_id, vec![], Nullability::NotNull);

        fn solve_uppers<'db>(
            db: &'db dyn vlie_salsa::Db,
            view: ClassViewKey<'db>,
            consumer: TypeId<'db>,
            uppers: &[Type<'db>],
        ) -> Type<'db> {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let t = sess.new_var(InferVarFlavour::Invocation);
            sess.set_return_type(applied(
                db,
                consumer,
                vec![TypeArg::Invariant(sess.var_type(db, t))],
                Nullability::NotNull,
            ));
            for (k, &u) in uppers.iter().enumerate() {
                sess.push_bound(t, Bound::upper(u, BoundSource::Argument(k as u16)));
            }
            sess.solve(
                db,
                &KotlinPolicy,
                CompletionMode::Kotlin(KotlinCompletionMode::Full),
            );
            assert!(!sess.inconsistent);
            sess.var(t).and_then(|v| v.instantiation).expect("solved")
        }

        // 1. Incomparable bounds `[I1, I2]` and `[I2, I1]` produce bit-for-bit
        //    identical interned `Type` values and printed forms.
        let forward = solve_uppers(db, view, consumer, &[i1, i2]);
        let reversed = solve_uppers(db, view, consumer, &[i2, i1]);
        assert_eq!(forward, reversed);
        assert_eq!(
            TypePrinter::new(db).display_type(forward),
            TypePrinter::new(db).display_type(reversed)
        );
        assert_eq!(TypePrinter::new(db).display_type(forward), "I1 & I2");

        // All 6 permutations of `[I1, I2, I3]` produce the exact same type.
        let expected_three = resolve_upper_glb(db, view, &[i1, i2, i3]);
        for perm in [
            [i1, i3, i2],
            [i2, i1, i3],
            [i2, i3, i1],
            [i3, i1, i2],
            [i3, i2, i1],
        ] {
            assert_eq!(resolve_upper_glb(db, view, &perm), expected_three);
        }

        // 2. Mixed nullable `I1?` and non-null `I2` yields non-null `I1 & I2`
        //    whose `I1` component is non-null, proving subtype of non-null `I1`.
        let mixed_a = solve_uppers(db, view, consumer, &[i1_null, i2]);
        let mixed_b = solve_uppers(db, view, consumer, &[i2, i1_null]);
        assert_eq!(mixed_a, mixed_b);
        assert_eq!(mixed_a, forward);
        let mut checker = SubtypeChecker::new(db, view);
        assert!(
            checker.is_subtype(mixed_a, i1),
            "I1? & I2 must normalize to non-null I1 & I2 and satisfy <: I1"
        );
        assert!(checker.is_subtype(mixed_a, i2));

        // 3. Platform `I1!` and non-null `I2` normalizes to non-null `I1 & I2`.
        assert_eq!(solve_uppers(db, view, consumer, &[i1_plat, i2]), forward);
        assert_eq!(solve_uppers(db, view, consumer, &[i2, i1_plat]), forward);

        // 4. Nullable `I1?` and platform `I2!` normalizes to platform `I1! & I2!`.
        let plat_a = resolve_upper_glb(db, view, &[i1_null, i2_plat]);
        let plat_b = resolve_upper_glb(db, view, &[i2_plat, i1_null]);
        assert_eq!(plat_a, plat_b);
        assert_eq!(plat_a.nullability(db), Nullability::Unknown);
        let TypeKind::Intersection(parts) = plat_a.kind(db) else {
            panic!("expected platform intersection, got {plat_a:?}");
        };
        assert_eq!(&**parts, &[i1_plat, i2_plat]);

        // 5. All-nullable `I1?` and `I2?` stays nullable `(I1? & I2?)?`.
        let all_null_a = resolve_upper_glb(db, view, &[i1_null, i2_null]);
        let all_null_b = resolve_upper_glb(db, view, &[i2_null, i1_null]);
        assert_eq!(all_null_a, all_null_b);
        assert_eq!(all_null_a.nullability(db), Nullability::Nullable);

        // 6. Mutually subtype-compatible bounds (`kotlin.collections.List` and
        //    `java.util.List`) pick the same canonical representative in either order.
        let kt_list = applied(
            db,
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("kotlin.collections", &["List"]),
            ),
            vec![],
            Nullability::NotNull,
        );
        let java_list = applied(
            db,
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.util", &["List"]),
            ),
            vec![],
            Nullability::NotNull,
        );
        let eq_a = resolve_upper_glb(db, view, &[kt_list, java_list]);
        let eq_b = resolve_upper_glb(db, view, &[java_list, kt_list]);
        assert_eq!(eq_a, eq_b);

        // 7. Two unbounded type parameters `[T, U]` keep top-level `NotNull`
        //    instead of manufacturing `(T & U)?`.
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::from_segments("", &["I1"]),
        );
        let tp0 = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let tp1 = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 1 },
            Nullability::NotNull,
        );
        let tp_glb = resolve_upper_glb(db, view, &[tp0, tp1]);
        assert_eq!(tp_glb.nullability(db), Nullability::NotNull);
        let TypeKind::Intersection(tp_parts) = tp_glb.kind(db) else {
            panic!("expected T & U intersection, got {tp_glb:?}");
        };
        assert_eq!(tp_parts.len(), 2);
        assert!(
            tp_parts.contains(&tp0) && tp_parts.contains(&tp1),
            "unbounded T & U must not force T & Any, got {tp_parts:?}"
        );

        // 8. End-to-end diamond DAG in canonical_type_key, Kotlin
        // resolve_upper_glb, and Java java_glb runs in O(|V|), not O(2^28).
        let pair_id = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Pair"]));
        let mut dag = i1;
        for _ in 0..28 {
            dag = Type::new(
                db,
                TypeKind::Applied {
                    base: pair_id,
                    args: Box::new([
                        vlie_types::TypeArg::Invariant(dag),
                        vlie_types::TypeArg::Invariant(dag),
                    ]),
                    outer: None,
                },
                Nullability::NotNull,
            );
        }
        let key = super::super::super::constraints::canonical_type_key(db, dag);
        assert!(
            key.len() < 4096,
            "expected linear DAG key, got {} bytes",
            key.len()
        );
        let kt_dag = resolve_upper_glb(db, view, &[dag, i2]);
        assert!(matches!(kt_dag.kind(db), TypeKind::Intersection(_)));
        let java_dag = crate::infer::java::java_glb(db, view, &[dag, i2]);
        assert!(matches!(java_dag.kind(db), TypeKind::Intersection(_)));
    }
}
