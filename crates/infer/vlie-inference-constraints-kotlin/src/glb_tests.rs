// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(test)]
mod tests {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use vlie_type_display::TypePrinter;
    use vlie_type_relations::SubtypeChecker;

    use crate::KotlinPolicy;
    use crate::resolve_upper_glb;
    use vlie_inference_constraints::bounds::{Bound, BoundSource};
    use vlie_inference_constraints::{CompletionMode, InferenceSession, KotlinCompletionMode};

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
            vlie_declaration_index::workspace_type_index(db)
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
                        vlie_type_model::TypeArg::Invariant(dag),
                        vlie_type_model::TypeArg::Invariant(dag),
                    ]),
                    outer: None,
                },
                Nullability::NotNull,
            );
        }
        let key = vlie_inference_constraints::constraints::canonical_type_key(db, dag);
        assert!(
            key.len() < 4096,
            "expected linear DAG key, got {} bytes",
            key.len()
        );
        let kt_dag = resolve_upper_glb(db, view, &[dag, i2]);
        assert!(matches!(kt_dag.kind(db), TypeKind::Intersection(_)));
        let java_dag = vlie_inference_constraints_java::java_glb(db, view, &[dag, i2]);
        assert!(matches!(java_dag.kind(db), TypeKind::Intersection(_)));
    }
}
