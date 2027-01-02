// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod occurrence {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_test_mocks::TestDb;

    use vlie_inference_constraints::InferenceSession;
    use vlie_inference_constraints_java::JavaPolicy;
    use vlie_salsa::Db;
    use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeKind};

    fn string(db: &dyn Db, nullability: Nullability) -> Type<'_> {
        let base = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["String"]),
        );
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

    /// What `replace_var` and `substitute` each make of `T[]`, `T` at the
    /// occurrence's nullability, once `T := solution`.
    fn substituted<'db>(
        db: &'db dyn Db,
        occurrence: Nullability,
        solution: Type<'db>,
    ) -> [Type<'db>; 2] {
        let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
        let id = sess.new_var(InferVarFlavour::Invocation);
        let var = Type::new(db, sess.var_type(db, id).kind(db).clone(), occurrence);
        let array = Type::new(db, TypeKind::Array(var), Nullability::NotNull);
        let replaced = sess.replace_var(db, array, id, solution);
        sess.fix(db, &JavaPolicy, id, solution);
        [replaced, sess.substitute(db, array)]
    }

    #[test]
    fn a_solution_with_one_nullability_keeps_it_at_any_occurrence() {
        use Nullability::{Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        let constant = vlie_type_model::IntegerConstant {
            value: Some(1),
            unsigned: false,
        };
        let literal = Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull);
        let solutions = [
            Type::new_primitive(db, vlie_type_model::PrimitiveType::Int),
            Type::new_unit(db),
            Type::new_error(db),
            literal,
        ];
        for solution in solutions {
            for occurrence in [Nullable, Unknown] {
                let array = Type::new(db, TypeKind::Array(solution), Nullability::NotNull);
                assert_eq!(substituted(db, occurrence, solution), [array, array]);
            }
        }
        let null = Type::null_type(db);
        let array = Type::new(db, TypeKind::Array(null), Nullability::NotNull);
        assert_eq!(substituted(db, Unknown, null), [array, array]);
    }

    #[test]
    fn a_variable_solution_takes_the_occurrence_until_it_is_fixed() {
        use Nullability::{NotNull, Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        for (occurrence, fixed, expected) in [
            (Unknown, NotNull, Unknown),
            (Unknown, Nullable, Unknown),
            (Nullable, NotNull, Nullable),
        ] {
            let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
            let a = sess.new_var(InferVarFlavour::Invocation);
            let b = sess.new_var(InferVarFlavour::Invocation);
            let var = Type::new(db, sess.var_type(db, a).kind(db).clone(), occurrence);
            let beta = sess.var_type(db, b);
            let replaced = sess.replace_var(db, var, a, beta);
            sess.fix(db, &JavaPolicy, a, beta);
            assert_eq!(sess.substitute(db, var), replaced);
            assert_eq!(replaced.nullability(db), occurrence);

            sess.fix(db, &JavaPolicy, b, string(db, fixed));
            assert_eq!(sess.substitute(db, replaced), string(db, expected));
        }
    }

    #[test]
    fn platform_occurrence_preserves_warning_projection() {
        use Nullability::{NotNull, Nullable, Unknown};
        use vlie_type_model::WarningEnhancementOrigin;

        let db = TestDb::new();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let parameter = Type::new(db, TypeKind::TypeParam { owner, index: 0 }, Unknown);
        for origin in [
            WarningEnhancementOrigin::JavaAnnotation,
            WarningEnhancementOrigin::ExplicitTypeArgument,
        ] {
            let nullable = string(db, Nullable);
            let expected = string(db, Unknown).with_warning_enhancement(db, nullable, origin);
            let array = Type::new(db, TypeKind::Array(expected), NotNull);
            for nullability in [NotNull, Unknown] {
                let solution =
                    string(db, nullability).with_warning_enhancement(db, nullable, origin);
                assert_eq!(substituted(db, Unknown, solution), [array, array]);
                assert_eq!(
                    vlie_type_views::owner_subst::substitute_owner_type_params(
                        db,
                        owner,
                        parameter,
                        &[solution],
                        None
                    ),
                    expected
                );
            }
        }
    }

    #[test]
    fn substitution_keeps_the_nullability_of_the_occurrence() {
        use Nullability::{NotNull, Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        for (occurrence, solution, expected) in [
            (Nullable, NotNull, Nullable),
            (Nullable, Unknown, Nullable),
            (Unknown, NotNull, Unknown),
            (Unknown, Nullable, Unknown),
            (NotNull, NotNull, NotNull),
            (NotNull, Nullable, Nullable),
            (NotNull, Unknown, Unknown),
        ] {
            let array = Type::new(db, TypeKind::Array(string(db, expected)), NotNull);
            assert_eq!(
                substituted(db, occurrence, string(db, solution)),
                [array, array],
                "{occurrence:?} occurrence of a {solution:?} solution",
            );
        }
    }
}

mod compound {
    use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use vlie_inference_constraints::InferenceSession;
    use vlie_inference_constraints_java::JavaPolicy;

    fn compounds<'db>(db: &'db dyn Db, owner: TypeId<'db>, leaf: Type<'db>) -> Vec<Type<'db>> {
        let other = Type::new_unit(db);
        [
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: Some(leaf),
            },
            TypeKind::Applied {
                base: owner,
                args: Box::new([
                    TypeArg::Invariant(leaf),
                    TypeArg::Covariant(leaf),
                    TypeArg::Contravariant(leaf),
                    TypeArg::Star,
                ]),
                outer: None,
            },
            TypeKind::Array(leaf),
            TypeKind::Function {
                receiver: Some(leaf),
                params: Box::new([other]),
                ret: other,
                suspend: true,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([leaf]),
                ret: other,
                suspend: false,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: leaf,
                suspend: false,
            },
            TypeKind::Intersection(Box::new([other, leaf])),
            TypeKind::Captured {
                owner,
                index: 1,
                upper: leaf,
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            TypeKind::Captured {
                owner,
                index: 1,
                upper: other,
                lower: Some(leaf),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            TypeKind::Flexible {
                lower: leaf,
                upper: other,
            },
            TypeKind::Flexible {
                lower: other,
                upper: leaf,
            },
        ]
        .into_iter()
        .map(|kind| Type::new(db, kind, Nullability::Nullable))
        .collect()
    }

    #[test]
    fn compound_mentions_checks_every_position() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let other = session.new_var(InferVarFlavour::Invocation);
        for ty in compounds(db, owner, session.var_type(db, id)) {
            assert!(session.mentions(db, ty, id), "{:?}", ty.kind(db));
            assert!(!session.mentions(db, ty, other), "{:?}", ty.kind(db));
            assert!(!session.is_ground(db, ty), "{:?}", ty.kind(db));
        }
    }

    #[test]
    fn compound_substitution_replaces_fixed_variables() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let fixed = Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let leaf = session.var_type(db, id);
        for ty in compounds(db, owner, leaf) {
            assert_eq!(session.substitute(db, ty), ty, "{:?}", ty.kind(db));
        }
        session.fix(db, &JavaPolicy, id, fixed);
        for nullable_occurrences in [false, true] {
            session.nullable_occurrences = nullable_occurrences;
            for occurrence in [
                Nullability::NotNull,
                Nullability::Nullable,
                Nullability::Unknown,
            ] {
                let occurrence_leaf = leaf.with_top_nullability(db, occurrence);
                let replacement = fixed.with_top_nullability(db, occurrence);
                for (ty, expected) in compounds(db, owner, occurrence_leaf)
                    .into_iter()
                    .zip(compounds(db, owner, replacement))
                {
                    assert_eq!(
                        session.substitute(db, ty),
                        expected,
                        "{occurrence:?} in {:?}",
                        ty.kind(db)
                    );
                    assert_eq!(
                        session.replace_var(db, ty, id, fixed),
                        expected,
                        "{occurrence:?} in {:?}",
                        ty.kind(db)
                    );
                }
            }
        }
    }

    #[test]
    fn compound_replace_var_rewrites_all_occurrences() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let leaf = session.var_type(db, id);
        let fixed = Type::new_never(db, Nullability::NotNull);
        for (ty, expected) in compounds(db, owner, leaf)
            .into_iter()
            .zip(compounds(db, owner, fixed))
        {
            assert_eq!(
                session.replace_var(db, ty, id, fixed),
                expected,
                "{:?}",
                ty.kind(db)
            );
        }
    }

    #[test]
    fn compound_owner_substitution_rewrites_bounds() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let leaf = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let fixed = Type::new_never(db, Nullability::NotNull);
        for (ty, expected) in
            compounds(db, owner, leaf)
                .into_iter()
                .zip(compounds(db, owner, fixed.or_null(db)))
        {
            assert_eq!(
                vlie_type_views::owner_subst::substitute_owner_type_params(
                    db,
                    owner,
                    ty,
                    &[fixed],
                    None
                ),
                expected,
                "{:?}",
                ty.kind(db)
            );
        }
        let self_param = Type::capture_self_placeholder(db, owner, 1);
        let capture = Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 1,
                upper: self_param,
                lower: Some(leaf),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let expected = Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 1,
                upper: self_param,
                lower: Some(fixed.or_null(db)),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        assert_eq!(
            vlie_type_views::owner_subst::substitute_owner_type_params(
                db,
                owner,
                capture,
                &[fixed],
                Some(Type::new_error(db))
            ),
            expected
        );
    }

    #[test]
    fn rename_owner_type_params_preserves_nullability_and_captures() {
        let db = TestDb::default();
        let db = db.db();
        let from_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("".into(), Box::new(["From".into()])),
        );
        let to_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("".into(), Box::new(["To".into()])),
        );
        for nullability in [
            Nullability::NotNull,
            Nullability::Nullable,
            Nullability::Unknown,
        ] {
            let from_leaf = Type::new(
                db,
                TypeKind::TypeParam {
                    owner: from_owner,
                    index: 0,
                },
                nullability,
            );
            let to_leaf = Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_owner,
                    index: 0,
                },
                nullability,
            );
            assert_eq!(
                vlie_type_views::owner_subst::rename_owner_type_params(
                    db, from_owner, to_owner, 1, from_leaf, None
                ),
                to_leaf,
                "{nullability:?}"
            );
            for (ty, expected) in compounds(db, from_owner, from_leaf)
                .into_iter()
                .zip(compounds(db, from_owner, to_leaf))
            {
                assert_eq!(
                    vlie_type_views::owner_subst::rename_owner_type_params(
                        db, from_owner, to_owner, 1, ty, None
                    ),
                    expected,
                    "{nullability:?} in {:?}",
                    ty.kind(db)
                );
            }
        }
        // Indices at or beyond `count` stay untouched under `on_missing = None`
        // and map to `on_missing` when supplied.
        let out_of_range = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 1,
            },
            Nullability::Unknown,
        );
        assert_eq!(
            vlie_type_views::owner_subst::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                out_of_range,
                None
            ),
            out_of_range
        );
        assert_eq!(
            vlie_type_views::owner_subst::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                out_of_range,
                Some(Type::new_error(db))
            ),
            Type::new_error(db)
        );
        // Warning enhancements are renamed alongside the base type, preserving
        // each side's nullability and the original enhancement origin,
        // including when only the warning enhancement mentions a type parameter.
        let from_platform = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let to_platform = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let from_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let to_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let base_and_enhanced = from_platform.with_warning_enhancement(
            db,
            from_non_null,
            vlie_type_model::WarningEnhancementOrigin::JavaAnnotation,
        );
        let expected_base_and_enhanced = to_platform.with_warning_enhancement(
            db,
            to_non_null,
            vlie_type_model::WarningEnhancementOrigin::JavaAnnotation,
        );
        assert_eq!(
            vlie_type_views::owner_subst::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                base_and_enhanced,
                None
            ),
            expected_base_and_enhanced
        );
        let concrete_base = Type::new(
            db,
            TypeKind::Applied {
                base: to_owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let from_nullable = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::Nullable,
        );
        let to_nullable = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::Nullable,
        );
        let enhancement_only = concrete_base.with_warning_enhancement(
            db,
            from_nullable,
            vlie_type_model::WarningEnhancementOrigin::ExplicitTypeArgument,
        );
        let expected_enhancement_only = concrete_base.with_warning_enhancement(
            db,
            to_nullable,
            vlie_type_model::WarningEnhancementOrigin::ExplicitTypeArgument,
        );
        assert_eq!(
            vlie_type_views::owner_subst::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                enhancement_only,
                None
            ),
            expected_enhancement_only
        );
        // Capture self-placeholders keep their identity while inner bounds rename.
        let self_param = Type::capture_self_placeholder(db, from_owner, 0);
        let capture = Type::new(
            db,
            TypeKind::Captured {
                owner: from_owner,
                index: 0,
                upper: self_param,
                lower: Some(from_platform),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let expected_capture = Type::new(
            db,
            TypeKind::Captured {
                owner: from_owner,
                index: 0,
                upper: self_param,
                lower: Some(to_platform),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        assert_eq!(
            vlie_type_views::owner_subst::rename_owner_type_params(
                db, from_owner, to_owner, 1, capture, None
            ),
            expected_capture
        );
    }
}
